//! The engines' options that let a model or a client run programs, change
//! files, reach other servers or open this computer to others, and what a
//! launch turns on with them (`llama_needs`, `mlx_needs`). `option_guard`
//! asks before such a launch.
//!
//! The list is llama-server b12110's. Its later sources override earlier
//! ones: the config.ini files, then variables, then the command line. A value
//! that switches an option off again counts only where the engine's source
//! says so; whatever is unclear counts as on, which costs a question.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::launch::{as_read, without_url_credentials};
use super::option_grammar::OptionGrammar;
use crate::launch_policy::decision::plain_inline;
use crate::launch_policy::Provenance;

/// What a listed option does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Tools,
    Agent,
    McpConfig,
    McpJson,
    Proxy,
    /// Where the tools run. It turns nothing on by itself.
    Runtime,
    Connect,
    /// The code others connect with. It turns nothing on by itself.
    ConnectCode,
    Media,
    Static,
    Slots,
}

/// One such option of llama-server b12110: its names, those that switch it
/// off, and the variable it is also read from.
pub(crate) struct RiskyOption {
    kind: Kind,
    pub(super) names: &'static [&'static str],
    off: &'static [&'static str],
    pub(super) variable: Option<&'static str>,
    /// Whether a value follows the name.
    value: bool,
    /// While it is on, llama-server allows only web pages of this computer
    /// (`origins::TOOLS`).
    pub(super) keeps_pages_local: bool,
}

const fn option(
    kind: Kind,
    names: &'static [&'static str],
    off: &'static [&'static str],
    variable: Option<&'static str>,
) -> RiskyOption {
    RiskyOption {
        kind,
        names,
        off,
        variable,
        value: !matches!(kind, Kind::Agent | Kind::Proxy | Kind::Connect),
        keeps_pages_local: matches!(
            kind,
            Kind::Tools | Kind::Agent | Kind::McpConfig | Kind::McpJson | Kind::Proxy
        ),
    }
}

/// The options, in the order ion names them.
pub(crate) const OPTIONS: &[RiskyOption] = &[
    option(Kind::Tools, &["--tools"], &[], Some("LLAMA_ARG_TOOLS")),
    option(
        Kind::Agent,
        &["-ag", "--agent"],
        &["-no-ag", "--no-agent"],
        Some("LLAMA_ARG_AGENT"),
    ),
    option(
        Kind::McpConfig,
        &["--mcp-servers-config"],
        &[],
        Some("LLAMA_ARG_MCP_SERVERS_CONFIG"),
    ),
    option(
        Kind::McpJson,
        &["--mcp-servers-json"],
        &[],
        Some("LLAMA_ARG_MCP_SERVERS_JSON"),
    ),
    option(
        Kind::Proxy,
        &["--ui-mcp-proxy", "--webui-mcp-proxy"],
        &["--no-ui-mcp-proxy", "--no-webui-mcp-proxy"],
        Some("LLAMA_ARG_UI_MCP_PROXY"),
    ),
    option(
        Kind::Runtime,
        &["--tools-runtime"],
        &[],
        Some("LLAMA_ARG_TOOLS_RUNTIME"),
    ),
    option(
        Kind::Connect,
        &["--connect"],
        &[],
        Some("LLAMA_ARG_CONNECT"),
    ),
    option(
        Kind::ConnectCode,
        &["--connect-code"],
        &[],
        Some("LLAMA_ARG_CONNECT_CODE"),
    ),
    option(Kind::Media, &["--media-path"], &[], None),
    option(
        Kind::Static,
        &["--path"],
        &[],
        Some("LLAMA_ARG_STATIC_PATH"),
    ),
    option(
        Kind::Slots,
        &["--slot-save-path"],
        &[],
        Some("LLAMA_ARG_SLOT_SAVE_PATH"),
    ),
];

/// The option of mlx_lm.server of this kind. The server loads the model a
/// request names, a folder or a Hugging Face name it downloads, with the same
/// setting as its own, so a client chooses whose code runs.
const MLX_CODE: &str = "--trust-remote-code";

/// The names and variables of the options that keep pages local, counted.
const LOCAL: (usize, usize) = {
    let (mut names, mut variables, mut at) = (0, 0, 0);
    while at < OPTIONS.len() {
        if OPTIONS[at].keeps_pages_local {
            names += OPTIONS[at].names.len();
            variables += OPTIONS[at].variable.is_some() as usize;
        }
        at += 1;
    }
    (names, variables)
};

/// The names of the options that keep pages local.
pub(super) const LOCAL_NAMES: [&str; LOCAL.0] = {
    let mut all = [""; LOCAL.0];
    let (mut at, mut filled) = (0, 0);
    while at < OPTIONS.len() {
        let mut name = 0;
        while OPTIONS[at].keeps_pages_local && name < OPTIONS[at].names.len() {
            all[filled] = OPTIONS[at].names[name];
            filled += 1;
            name += 1;
        }
        at += 1;
    }
    all
};

/// Their variables.
pub(super) const LOCAL_VARIABLES: [&str; LOCAL.1] = {
    let mut all = [""; LOCAL.1];
    let (mut at, mut filled) = (0, 0);
    while at < OPTIONS.len() {
        if let (true, Some(variable)) = (OPTIONS[at].keeps_pages_local, OPTIONS[at].variable) {
            all[filled] = variable;
            filled += 1;
        }
        at += 1;
    }
    all
};

/// One option a launch turns on, as ion's question shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnedOn {
    /// "--tools".
    pub option: String,
    /// Its value on one line; None for an option without one, and for one
    /// whose value may hold keys.
    pub value: Option<String>,
    /// Where it is set: "Extra arguments in Settings".
    pub place: String,
    /// What it allows, as one sentence.
    pub allows: String,
}

/// What a launch allows a model or a client with these options.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Needs {
    pub(crate) options: Vec<TurnedOn>,
    /// The same for comparing with what was confirmed: each names an option
    /// with what its value allows. A value that may hold keys is hashed.
    pub(crate) grants: BTreeSet<String>,
    /// Why ion cannot tell what the launch allows: a file cannot be read.
    pub(crate) unreadable: Option<String>,
}

/// The grant that covers each single tool.
const EVERY_TOOL: &str = "--tools=all";

/// Whether `confirmed` allows what `grant` does.
fn covers(confirmed: &BTreeSet<String>, grant: &str) -> bool {
    confirmed.contains(grant) || (grant.starts_with("--tools=") && confirmed.contains(EVERY_TOOL))
}

impl Needs {
    /// Whether everything the launch allows is among `confirmed`.
    pub(crate) fn covered(&self, confirmed: &BTreeSet<String>) -> bool {
        self.grants.iter().all(|grant| covers(confirmed, grant))
    }

    /// The grants that are not among `confirmed`.
    pub(crate) fn open(&self, confirmed: &BTreeSet<String>) -> BTreeSet<String> {
        let open = |grant: &&String| !covers(confirmed, grant);
        self.grants.iter().filter(open).cloned().collect()
    }

    /// The options turned on, each once.
    pub(crate) fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for turned_on in &self.options {
            if !names.contains(&turned_on.option) {
                names.push(turned_on.option.clone());
            }
        }
        names
    }
}

/// A value and where it was set.
#[derive(Debug, Clone, PartialEq)]
struct Set {
    option: &'static str,
    value: String,
    place: String,
}

/// What llama-server has read so far; a later source replaces an earlier one.
#[derive(Default)]
struct State {
    tools: Option<Set>,
    proxy: Option<Set>,
    runtime: Option<Set>,
    config: Option<Set>,
    json: Option<Set>,
    connect: Option<Set>,
    code: Option<Set>,
    media: Option<Set>,
    files: Option<Set>,
    slots: Option<Set>,
}

impl State {
    /// `option` with `value`, which is ignored for an option without one. An
    /// empty value names nothing, so the option is off. `--agent` turns on
    /// every tool and the proxy.
    fn turn_on(&mut self, option: &RiskyOption, value: &str, place: &str) {
        let long = option.names.iter().find(|name| name.starts_with("--"));
        let set = |value: &str| Set {
            option: long.copied().unwrap_or_default(),
            value: value.to_string(),
            place: place.to_string(),
        };
        let named = (!value.is_empty()).then(|| set(value));
        match option.kind {
            Kind::Agent => {
                self.tools = Some(set("all"));
                self.proxy = Some(set(""));
            }
            Kind::Proxy => self.proxy = Some(set("")),
            Kind::Connect => self.connect = Some(set("")),
            Kind::Tools => self.tools = named,
            Kind::McpConfig => self.config = named,
            Kind::McpJson => self.json = named,
            Kind::Runtime => self.runtime = named,
            Kind::ConnectCode => self.code = named,
            Kind::Media => self.media = named,
            Kind::Static => self.files = named,
            Kind::Slots => self.slots = named,
        }
    }

    /// `--no-agent` clears every tool and the proxy, whatever set them.
    fn turn_off(&mut self, option: &RiskyOption) {
        if option.kind == Kind::Agent {
            self.tools = None;
        }
        self.proxy = None;
    }

    /// One config.ini. llama-server applies `[*]`, then `[default]`, which
    /// also holds the lines before the first section. A section that comes
    /// again starts anew, and of a key that comes again the last one counts.
    /// Its keys are options without their dashes, or variables.
    fn read_ini(&mut self, text: &str) {
        let mut sections: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
        let mut section = "default";
        for line in text.split(['\n', '\r']) {
            let line = line.trim_start();
            if let Some(header) = line.strip_prefix('[') {
                section = header.split(']').next().unwrap_or_default().trim_start();
                sections.insert(section, BTreeMap::new());
            } else if let Some((key, value)) = line.split_once('=') {
                let value = value.split([';', '#']).next().unwrap_or_default().trim();
                sections
                    .entry(section)
                    .or_default()
                    .insert(key.trim_end(), value);
            }
        }
        let place = "a llama.cpp config.ini";
        for section in ["*", "default"] {
            let keys = sections.remove(section).unwrap_or_default();
            // Last, as it covers what the others name.
            let (agent, others): (Vec<_>, Vec<_>) = keys
                .into_iter()
                .filter_map(|(key, value)| in_ini(key).map(|found| (found, value)))
                .partition(|((option, _), _)| option.kind == Kind::Agent);
            for ((option, negated), value) in others.into_iter().chain(agent) {
                let on = match option.kind {
                    Kind::Agent | Kind::Proxy => truthy(value) != negated,
                    // `connect = false` opens the tunnel too.
                    _ => true,
                };
                if on {
                    self.turn_on(option, value, place);
                } else if option.kind == Kind::Proxy {
                    self.turn_off(option);
                }
            }
        }
    }

    /// The variables. `LLAMA_ARG_NO_X`, whatever its value, switches an
    /// option with a negated name off and wins over `LLAMA_ARG_X`.
    fn read_variables(&mut self, inherited: &[(String, String)]) {
        let value = |variable: &str| {
            let is = |name: &str| {
                name == variable || (cfg!(windows) && name.eq_ignore_ascii_case(variable))
            };
            let found = inherited.iter().find(|(name, _)| is(name));
            found.map(|(_, value)| value.as_str())
        };
        // `--agent` last, as it covers what the others name.
        let agent = |option: &&RiskyOption| option.kind == Kind::Agent;
        let others = OPTIONS.iter().filter(|option| !agent(option));
        for option in others.chain(OPTIONS.iter().filter(agent)) {
            let Some(variable) = option.variable else {
                continue;
            };
            let negated = variable.replacen("LLAMA_ARG_", "LLAMA_ARG_NO_", 1);
            let off = !option.off.is_empty() && value(&negated).is_some();
            let Some(text) = value(variable).or(off.then_some("")) else {
                continue;
            };
            let on = match option.kind {
                Kind::Agent | Kind::Proxy => !off && !falsy(text),
                Kind::Connect => truthy(text),
                _ => true,
            };
            if on {
                self.turn_on(option, text, &format!("the variable {variable}"));
            } else if option.kind == Kind::Proxy {
                self.turn_off(option);
            }
        }
    }

    /// The command line, read with the binary's `grammar` when ion has one.
    fn read_words(&mut self, words: &[(Provenance, &str)], grammar: Option<&OptionGrammar>) {
        let mut index = 0;
        // Whether this word may be the value of an option ion does not know.
        let mut unsure = false;
        while let Some((provenance, word)) = words.get(index) {
            index += 1;
            let read = as_read(word);
            let (name, inline) = match word.split_once('=') {
                Some((name, value)) => (as_read(name), Some(value)),
                None => (read, None),
            };
            let name = name.as_str();
            let on = OPTIONS.iter().find(|option| option.names.contains(&name));
            let off = OPTIONS.iter().find(|option| option.off.contains(&name));
            if let Some(option) = on {
                let next = words.get(index).map(|(_, value)| *value);
                let value = inline.or(next.filter(|_| option.value));
                self.turn_on(option, value.unwrap_or_default(), &place(*provenance));
                if option.value && inline.is_none() && !unsure {
                    index += 1;
                }
            } else if let (Some(option), false) = (off, unsure) {
                self.turn_off(option);
            } else if let Some(spec) = grammar.and_then(|grammar| grammar.lookup(word)) {
                index += usize::from(spec.arity);
            } else if word.starts_with('-') {
                unsure = true;
                continue;
            }
            unsure = false;
        }
    }

    fn needs(self) -> Needs {
        let mut needs = Needs::default();
        let mut add = |set: &Set, value: Option<String>, allows: String| {
            needs.options.push(TurnedOn {
                option: set.option.into(),
                value,
                place: set.place.clone(),
                allows,
            });
        };
        let mut grants = BTreeSet::new();
        let mut unreadable = None;
        // One sentence for both when one `--agent` turned both on.
        let both = match (&self.tools, &self.proxy) {
            (Some(tools), Some(proxy)) => {
                (tools.option, &tools.place) == (proxy.option, &proxy.place)
            }
            _ => false,
        };
        if let Some(tools) = &self.tools {
            let names = tool_names(&tools.value);
            let does = tools_do(&names);
            // A request names another place with the header x-tool-runtime,
            // with or without --tools-runtime.
            let there = match self.runtime {
                Some(_) => "where --tools-runtime says",
                None => "on this computer, and in a running container or on a computer reached over SSH if a request names one",
            };
            let through = if both {
                ", and reach other servers through this computer"
            } else {
                ""
            };
            add(
                tools,
                (tools.option != AGENT).then(|| shown(&tools.value)),
                format!("The model and anyone using this server can {does} {there}{through}."),
            );
            if names.contains("all") {
                grants.insert(EVERY_TOOL.to_string());
            } else {
                grants.extend(names.iter().map(|name| format!("--tools={name}")));
            }
            let runtime = self.runtime.as_ref().map(|set| set.value.as_str());
            grants.insert(format!("--tools-runtime={}", runtime.unwrap_or_default()));
            if let Some(runtime) = &self.runtime {
                add(
                    runtime,
                    Some(shown(&runtime.value)),
                    "The tools run in the place this option names, or in a running container or on a computer reached over SSH if a request names one."
                        .into(),
                );
            }
        }
        if let Some(proxy) = &self.proxy {
            grants.insert("--ui-mcp-proxy".into());
            if !both {
                add(
                    proxy,
                    None,
                    "Anyone using this server can reach other servers through this computer."
                        .into(),
                );
            }
        }
        if let Some(config) = &self.config {
            add(config, Some(shown(&config.value)), "Starts the programs this file names, and lets the model and anyone using this server use them.".into());
            match file_hash(Path::new(&config.value)) {
                Ok(hash) => {
                    grants.insert(format!(
                        "--mcp-servers-config={}#{hash}",
                        whole(&config.value)
                    ));
                }
                Err(why) => {
                    unreadable = Some(format!(
                        "ion cannot check the file that --mcp-servers-config names ({}): {why}.",
                        config.place
                    ));
                }
            }
        }
        if let Some(json) = &self.json {
            add(json, None, "Starts the programs its JSON names, and lets the model and anyone using this server use them.".into());
            grants.insert(format!(
                "--mcp-servers-json#{}",
                hash(json.value.as_bytes())
            ));
        }
        if let Some(connect) = &self.connect {
            let code = self.code.as_ref().map_or(
                "the code that llama-server makes at each start and writes to its log",
                |_| "the code given with --connect-code",
            );
            add(connect, None, format!("Opens this server to other computers over the internet; whoever has {code} can connect."));
            let code = self
                .code
                .as_ref()
                .map(|code| hash(code.value.replace(['-', ' '], "").as_bytes()));
            grants.insert(format!("--connect#{}", code.unwrap_or_default()));
        }
        for (folder, allows) in [
            (
                &self.media,
                "Anyone using this server can have pictures, sound and video in this folder read.",
            ),
            (
                &self.files,
                "Anyone using this server can read the files in this folder.",
            ),
            (
                &self.slots,
                "Anyone using this server can write files into this folder.",
            ),
        ] {
            if let Some(folder) = folder {
                add(folder, Some(shown(&folder.value)), allows.into());
                grants.insert(format!("{}={}", folder.option, whole(&folder.value)));
            }
        }
        Needs {
            grants,
            unreadable,
            ..needs
        }
    }
}

const AGENT: &str = "--agent";

/// The option a config.ini `key` sets, and whether it is a negated name,
/// which inverts the value there. `LLAMA_ARG_NO_X` does not.
fn in_ini(key: &str) -> Option<(&'static RiskyOption, bool)> {
    let is = |name: &&str| name.trim_start_matches('-') == key;
    OPTIONS.iter().find_map(|option| {
        let variable = option.variable.is_some_and(|variable| {
            variable == key
                || (!option.off.is_empty()
                    && variable.replacen("LLAMA_ARG_", "LLAMA_ARG_NO_", 1) == key)
        });
        if variable || option.names.iter().any(is) {
            Some((option, false))
        } else {
            option.off.iter().any(is).then_some((option, true))
        }
    })
}

/// The words llama-server takes for yes and no.
fn truthy(value: &str) -> bool {
    matches!(value, "on" | "enabled" | "true" | "1")
}
fn falsy(value: &str) -> bool {
    matches!(value, "off" | "disabled" | "false" | "0")
}

/// Where a word of the command line was set, as the question names it.
fn place(provenance: Provenance) -> String {
    match provenance {
        Provenance::ExtraArgsSettings => "Extra arguments in Settings",
        Provenance::ExtraArgsLaunch => "Extra arguments of this setup",
        Provenance::Extension => "a launch policy extension",
        other => other.label(),
    }
    .into()
}

/// The tools a `--tools` value names. llama-server reads it as CSV.
fn tool_names(value: &str) -> BTreeSet<String> {
    let names = value.split(',').map(|name| name.replace('"', ""));
    names.map(|name| name.trim().to_string()).collect()
}

/// What the tools `names` do, after "can".
fn tools_do(names: &BTreeSet<String>) -> String {
    let has =
        |wanted: &[&str]| names.contains("all") || wanted.iter().any(|name| names.contains(*name));
    const READ: &[&str] = &["read_file", "file_glob_search", "grep_search"];
    const CHANGE: &[&str] = &["write_file", "edit_file"];
    const RUN: &[&str] = &["exec_shell_command"];
    const SEE: &[&str] = &["get_info"];
    let mut does: Vec<&str> = Vec::new();
    for (tools, what) in [
        (RUN, "run programs"),
        (READ, "read files"),
        (CHANGE, "change files"),
    ] {
        if has(tools) {
            does.push(what);
        }
    }
    if does.is_empty() && has(SEE) {
        does.push("see the name and version of the system");
    }
    let known =
        |name: &String| name == "all" || [READ, CHANGE, RUN, SEE].concat().contains(&name.as_str());
    if !names.iter().all(known) {
        does.push("use tools ion does not know");
    }
    match does.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
        None => String::new(),
    }
}

/// The longest value the question shows, in characters.
const SHOWN: usize = 200;

/// `value` on one line, without the user information of its URLs.
fn shown(value: &str) -> String {
    let text = plain_inline(&without_url_credentials(value));
    match text.char_indices().nth(SHOWN) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    }
}

/// `path` from the root: the engine starts in ion's working folder, which can
/// be another one at sign-in.
fn whole(path: &str) -> String {
    std::path::absolute(path).map_or_else(|_| path.to_string(), |path| path.display().to_string())
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The most ion reads of an MCP server file.
const FILE_LIMIT: u64 = 4 * 1024 * 1024;

fn file_hash(path: &Path) -> Result<String, &'static str> {
    let missing = "it is missing or cannot be read";
    if !std::fs::metadata(path).map_err(|_| missing)?.is_file() {
        return Err("it is not a file");
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|_| missing)?;
    let read = file.take(FILE_LIMIT + 1).read_to_end(&mut bytes);
    read.map_err(|_| missing)?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err("it is larger than 4 MiB");
    }
    Ok(hash(&bytes))
}

/// Whether `words` hold the name of a listed option. Without one the binary's
/// option list changes nothing of what they turn on.
pub(crate) fn names_any(words: &[(Provenance, &str)]) -> bool {
    words.iter().any(|(_, word)| {
        let name = as_read(word.split('=').next().unwrap_or_default());
        let name = name.as_str();
        let listed =
            |option: &RiskyOption| option.names.contains(&name) || option.off.contains(&name);
        OPTIONS.iter().any(listed)
    })
}

/// What a llama-server launch turns on: its `config_files` that are there
/// (`true`), the `inherited` variables, then its `words`, each with its
/// source, read with the binary's option `grammar` when ion has one.
pub(crate) fn llama_needs(
    config_files: &[(PathBuf, bool)],
    inherited: &[(String, String)],
    words: &[(Provenance, &str)],
    grammar: Option<&OptionGrammar>,
) -> Needs {
    let mut state = State::default();
    let mut unread = false;
    for (path, _) in config_files.iter().filter(|(_, present)| *present) {
        match super::origins::read_bounded(path) {
            Some(text) => state.read_ini(&text),
            None => unread = true,
        }
    }
    state.read_variables(inherited);
    state.read_words(words, grammar);
    let mut needs = state.needs();
    if unread {
        let why = "ion cannot read llama.cpp's config.ini, which may turn on tools.";
        needs.unreadable.get_or_insert(why.into());
    }
    needs
}

/// What an MLX launch turns on.
pub(crate) fn mlx_needs(words: &[(Provenance, &str)]) -> Needs {
    let mut needs = Needs::default();
    let mut index = 0;
    while let Some((provenance, word)) = words.get(index) {
        index += 1;
        if *word == MLX_CODE {
            needs.options = vec![TurnedOn {
                option: MLX_CODE.into(),
                value: None,
                place: place(*provenance),
                allows: "Programs in a model's folder run on this computer, also those of another model that a request names.".into(),
            }];
            needs.grants.insert(MLX_CODE.into());
        }
        index += usize::from(super::mlx_options::arity(word).unwrap_or(0));
    }
    needs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn b12110() -> OptionGrammar {
        OptionGrammar::from_help(include_str!("fixtures/llama-server-help-b12110.txt")).unwrap()
    }

    fn extra<'a>(words: &[&'a str]) -> Vec<(Provenance, &'a str)> {
        let word = |word: &&'a str| (Provenance::ExtraArgsLaunch, *word);
        words.iter().map(word).collect()
    }

    /// What the words alone allow, with and without the option list.
    fn given(words: &[&str]) -> Needs {
        let needs = llama_needs(&[], &[], &extra(words), Some(&b12110()));
        assert_eq!(needs, llama_needs(&[], &[], &extra(words), None));
        needs
    }

    fn grants(needs: &Needs) -> Vec<&str> {
        needs.grants.iter().map(String::as_str).collect()
    }

    fn from_ini(text: &str) -> Needs {
        let mut state = State::default();
        state.read_ini(text);
        state.needs()
    }

    fn from_variables(variables: &[(&str, &str)]) -> Needs {
        let pair = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        let inherited: Vec<_> = variables.iter().map(pair).collect();
        llama_needs(&[], &inherited, &[], None)
    }

    const HERE: &str = "--tools-runtime=";
    const EVERYTHING: [&str; 3] = [EVERY_TOOL, HERE, "--ui-mcp-proxy"];

    #[test]
    fn the_list_is_what_the_engine_lists() {
        let grammar = b12110();
        for option in OPTIONS {
            for name in option.names.iter().chain(option.off) {
                let spec = grammar.lookup(name).unwrap();
                assert_eq!(spec.arity, option.value as u8, "{name}");
                let all = [option.names, option.off].concat();
                assert_eq!(spec.names, all, "{name}");
            }
            let spec = grammar.lookup(option.names[0]).unwrap();
            assert_eq!(spec.env.as_deref(), option.variable, "{:?}", option.kind);
        }
    }

    #[test]
    fn each_option_turns_on_what_it_names_and_ordinary_ones_nothing() {
        for (words, expected) in [
            (
                &["--tools", "read_file,get_info"][..],
                &["--tools-runtime=", "--tools=get_info", "--tools=read_file"][..],
            ),
            (&["--tools", "read_file,\"all\""], &[HERE, EVERY_TOOL]),
            (&["--tools=read_file"], &[HERE, "--tools=read_file"]),
            (&["-ag"], &[HERE, EVERY_TOOL, "--ui-mcp-proxy"]),
            (&["--agent"], &[HERE, EVERY_TOOL, "--ui-mcp-proxy"]),
            (&["--ui_mcp_proxy"], &["--ui-mcp-proxy"]),
            (&["--webui-mcp-proxy"], &["--ui-mcp-proxy"]),
            (&["--connect"], &["--connect#"]),
            (
                &["--tools", "get_info", "--tools-runtime", "docker:x"],
                &["--tools-runtime=docker:x", "--tools=get_info"],
            ),
        ] {
            assert_eq!(grants(&given(words)), expected, "{words:?}");
        }
        for (option, kind) in [
            ("--media-path", "read"),
            ("--path", "read"),
            ("--slot-save-path", "write"),
        ] {
            let needs = given(&[option, "folder"]);
            assert_eq!(grants(&needs), [format!("{option}={}", whole("folder"))]);
            assert!(needs.options[0].allows.contains(kind), "{option}");
        }
        for words in [
            &[][..],
            &[
                "--jinja",
                "--temp",
                "0.5",
                "--host",
                "0.0.0.0",
                "--metrics",
                "--cors-origins",
                "*",
            ],
            // Neither does anything without the option it belongs to.
            &["--tools-runtime", "docker:x"],
            &["--connect-code", "0123"],
        ] {
            assert_eq!(given(words), Needs::default(), "{words:?}");
        }
    }

    #[test]
    fn an_option_is_off_again_only_where_the_engine_says_so() {
        for (words, expected) in [
            (&["--agent", "--no-agent"][..], &[][..]),
            (&["--tools", "all", "--ui-mcp-proxy", "-no-ag"], &[]),
            (&["--no-agent", "--agent"], &EVERYTHING[..]),
            (&["--agent", "--no-ui-mcp-proxy"], &[EVERY_TOOL, HERE]),
            (&["--ui-mcp-proxy", "--no-webui-mcp-proxy"], &[]),
            (
                &["--tools", "all", "--tools", "get_info"],
                &["--tools=get_info", HERE],
            ),
            (
                &["--agent", "--tools", "get_info"],
                &["--tools=get_info", HERE, "--ui-mcp-proxy"],
            ),
            (&["--path", "folder", "--path", ""], &[]),
            // Nothing switches the tunnel off.
            (&["--connect", "--no-agent"], &["--connect#"]),
        ] {
            let expected: BTreeSet<String> =
                expected.iter().map(|grant| grant.to_string()).collect();
            assert_eq!(given(words).grants, expected, "{words:?}");
        }
        // MCP servers stay with --no-agent.
        assert_eq!(
            given(&["--mcp-servers-json", "{}", "--no-agent"])
                .grants
                .len(),
            1
        );
    }

    #[test]
    fn a_value_that_spells_an_option_is_none_and_never_hides_one() {
        let grammar = b12110();
        let read = |words: &[&str], grammar| llama_needs(&[], &[], &extra(words), grammar);
        assert_eq!(
            read(&["--alias", "--agent"], Some(&grammar)),
            Needs::default()
        );
        // Without the option list ion cannot tell, so it counts.
        assert_eq!(read(&["--alias", "--agent"], None).grants.len(), 3);
        assert_eq!(
            read(&["--agent", "--unknown", "--no-agent"], None)
                .grants
                .len(),
            3
        );
        assert_eq!(
            read(&["--agent", "--threads", "8", "--no-agent"], None),
            Needs::default()
        );
        let hidden = read(&["--unknown", "--path", "--tools", "all"], None);
        assert!(hidden.grants.contains(EVERY_TOOL));
    }

    #[test]
    fn the_option_list_matters_only_beside_a_listed_name() {
        for words in [
            &["--tools=x"][..],
            &["-ag"],
            &["--no_agent"],
            &["--metrics", "--no-webui-mcp-proxy"],
        ] {
            assert!(names_any(&extra(words)), "{words:?}");
        }
        for words in [&[][..], &["--temp", "0.5", "--alias", "tools"]] {
            assert!(!names_any(&extra(words)), "{words:?}");
        }
    }

    #[test]
    fn a_config_ini_is_read_as_llama_server_reads_it() {
        for text in [
            "agent = on",
            "ag = 1",
            "no-agent = false",
            "[*]\nLLAMA_ARG_AGENT = true",
            "[x]\ntools = all\n[default]\r\nagent=enabled ; note",
        ] {
            let needs = from_ini(text);
            assert_eq!(needs.grants, EVERYTHING.map(String::from).into(), "{text}");
            assert_eq!(needs.options[0].place, "a llama.cpp config.ini");
        }
        for text in [
            "",
            "# tools = all",
            "; agent = on",
            "[some-model]\ntools = all",
            "agent = false",
            "no-agent = true",
            "ui-mcp-proxy = on\n[default]\nx = 1",
            "ui-mcp-proxy = off",
            "tools-runtime = docker:x",
        ] {
            assert_eq!(from_ini(text), Needs::default(), "{text}");
        }
        assert_eq!(grants(&from_ini("connect = false")), ["--connect#"]);
        assert_eq!(
            grants(&from_ini("tools = all # everything\ntools = get_info")),
            [HERE, "--tools=get_info"]
        );
        // Not clear in the engine's source, so it stays on.
        assert_eq!(
            grants(&from_ini("tools = get_info\nagent = off")),
            [HERE, "--tools=get_info"]
        );
        assert!(from_ini("agent = on\ntools = get_info")
            .grants
            .contains(EVERY_TOOL));
        assert_eq!(
            from_ini("[default]\nui-mcp-proxy = on\n[*]\nui-mcp-proxy = off")
                .grants
                .len(),
            1
        );
    }

    #[test]
    fn a_variable_is_read_as_llama_server_reads_it() {
        for option in OPTIONS.iter().filter(|option| option.value) {
            let Some(variable) = option.variable else {
                continue;
            };
            let expected = !matches!(
                option.kind,
                Kind::Runtime | Kind::ConnectCode | Kind::McpConfig
            );
            assert_eq!(
                !from_variables(&[(variable, "x")]).grants.is_empty(),
                expected,
                "{variable}"
            );
        }
        for value in ["1", "on", "true", "enabled", "perhaps"] {
            let needs = from_variables(&[("LLAMA_ARG_AGENT", value)]);
            assert_eq!(needs.grants, EVERYTHING.map(String::from).into(), "{value}");
            assert_eq!(needs.options[0].place, "the variable LLAMA_ARG_AGENT");
        }
        for (variables, count) in [
            (&[("LLAMA_ARG_AGENT", "0")][..], 0),
            (&[("LLAMA_ARG_AGENT", "1"), ("LLAMA_ARG_NO_AGENT", "0")], 0),
            (&[("LLAMA_ARG_UI_MCP_PROXY", "1")], 1),
            (
                &[
                    ("LLAMA_ARG_UI_MCP_PROXY", "1"),
                    ("LLAMA_ARG_NO_UI_MCP_PROXY", ""),
                ],
                0,
            ),
            (&[("LLAMA_ARG_CONNECT", "1")], 1),
            (&[("LLAMA_ARG_CONNECT", "false")], 0),
            (
                &[("LLAMA_ARG_NO_TOOLS", "1"), ("LLAMA_ARG_TOOLS", "get_info")],
                2,
            ),
            (&[("LLAMA_ARG_MEDIA_PATH", "x")], 0),
        ] {
            assert_eq!(
                from_variables(variables).grants.len(),
                count,
                "{variables:?}"
            );
        }
    }

    #[test]
    fn a_later_source_replaces_an_earlier_one() {
        let dir = TempDir::new("risky-ini");
        let [first, second, absent] = ["1.ini", "2.ini", "3.ini"].map(|name| dir.path().join(name));
        std::fs::write(&first, "tools = all\nui-mcp-proxy = on").unwrap();
        std::fs::write(&second, "tools = read_file\nui-mcp-proxy = off").unwrap();
        let files = [(first, true), (second, true), (absent.clone(), false)];
        let needs = |variables: &[(String, String)], words: &[(Provenance, &str)]| {
            let needs = llama_needs(&files, variables, words, None);
            let tools = needs
                .options
                .iter()
                .find(|on| on.option == "--tools")
                .unwrap()
                .clone();
            assert_eq!(needs.grants.len(), 2, "{needs:?}");
            (tools.value.unwrap(), tools.place)
        };
        let variable = [("LLAMA_ARG_TOOLS".to_string(), "get_info".to_string())];
        let settings = (Provenance::ExtraArgsSettings, "--tools");
        let words = [settings, (settings.0, "grep_search")];
        let extension = [
            words[0],
            words[1],
            (Provenance::Extension, "--tools"),
            (Provenance::Extension, "edit_file"),
        ];
        let is = |value: &str, place: &str| (value.to_string(), place.to_string());
        assert_eq!(needs(&[], &[]), is("read_file", "a llama.cpp config.ini"));
        assert_eq!(
            needs(&variable, &[]),
            is("get_info", "the variable LLAMA_ARG_TOOLS")
        );
        assert_eq!(
            needs(&variable, &words),
            is("grep_search", "Extra arguments in Settings")
        );
        assert_eq!(
            needs(&variable, &extension),
            is("edit_file", "a launch policy extension")
        );
        let unread = llama_needs(&[(absent, true)], &[], &[], None);
        assert!(unread.unreadable.is_some());
    }

    #[test]
    fn a_confirmation_covers_the_same_or_less_and_nothing_more() {
        let dir = TempDir::new("risky-covers");
        let file = dir.path().join("servers.json");
        let path = file.to_str().unwrap();
        std::fs::write(&file, "{}").unwrap();
        let mcp = given(&["--mcp-servers-config", path]);
        assert!(mcp.unreadable.is_none());
        for (confirmed, needed, covered) in [
            (
                &["--tools", "read_file,get_info"][..],
                &["--tools", "get_info"][..],
                true,
            ),
            (
                &["--tools", "read_file"],
                &["--tools", "read_file,edit_file"],
                false,
            ),
            (&["--tools", "all"], &["--tools", "edit_file"], true),
            (&["--tools", "edit_file"], &["--tools", "all"], false),
            (&["--agent"], &["--tools", "all", "--ui-mcp-proxy"], true),
            (&["--tools", "all"], &["--agent"], false),
            (
                &["--tools", "all", "--tools-runtime", "docker:x"],
                &["--tools", "all"],
                false,
            ),
            (
                &["--tools", "all", "--tools-runtime", "ssh:a"],
                &["--tools", "all", "--tools-runtime", "ssh:b"],
                false,
            ),
            (
                &["--mcp-servers-json", "{\"a\":1}"],
                &["--mcp-servers-json", "{\"a\":2}"],
                false,
            ),
            (
                &["--connect"],
                &["--connect", "--connect-code", "1234"],
                false,
            ),
            (
                &["--connect", "--connect-code", "12-34"],
                &["--connect", "--connect-code", "1234"],
                true,
            ),
            (&["--media-path", "a"], &["--media-path", "b"], false),
            (&["--media-path", "a"], &["--path", "a"], false),
            (&["--connect"], &[], true),
        ] {
            assert_eq!(
                given(needed).covered(&given(confirmed).grants),
                covered,
                "{confirmed:?} {needed:?}"
            );
        }
        assert!(given(&["--mcp-servers-config", path]).covered(&mcp.grants));
        std::fs::write(&file, "{\"mcpServers\":{}}").unwrap();
        assert!(!given(&["--mcp-servers-config", path]).covered(&mcp.grants));
        for gone in [
            dir.path().join("none").to_str().unwrap(),
            dir.path().to_str().unwrap(),
        ] {
            assert!(given(&["--mcp-servers-config", gone]).unreadable.is_some());
        }
    }

    #[test]
    fn a_value_that_may_hold_a_key_is_neither_shown_nor_kept() {
        let needs = given(&[
            "--mcp-servers-json",
            "{\"env\":{\"K\":\"secret-1\"}}",
            "--connect",
            "--connect-code",
            "secret-2",
            "--path",
            "https://me:secret-3@host/",
        ]);
        let shown = serde_json::to_string(&needs.options).unwrap();
        assert!(!shown.contains("secret"), "{shown}");
        for grant in needs
            .grants
            .iter()
            .filter(|grant| !grant.starts_with("--path"))
        {
            assert!(!grant.contains("secret"), "{grant}");
        }
        assert_eq!(needs.options.len(), 3);
        let long = "x".repeat(SHOWN + 1);
        let value = given(&["--path", &long]).options[0].value.clone().unwrap();
        assert_eq!(value.chars().count(), SHOWN + 1);
        assert!(value.ends_with('…'));
        assert_eq!(shown_line("a\nb"), "a b");
    }

    fn shown_line(value: &str) -> String {
        given(&["--path", value]).options[0].value.clone().unwrap()
    }

    #[test]
    fn a_sentence_says_what_the_tools_do() {
        // A request can send a tool elsewhere, without --tools-runtime too.
        let there = "on this computer, and in a running container or on a computer reached over SSH if a request names one";
        for (value, does) in [
            ("read_file,grep_search", "read files"),
            (
                "write_file,read_file,exec_shell_command",
                "run programs, read files and change files",
            ),
            ("get_info", "see the name and version of the system"),
            (
                "get_info,new_tool",
                "see the name and version of the system and use tools ion does not know",
            ),
        ] {
            let needs = given(&["--tools", value]);
            assert_eq!(
                needs.options[0].allows,
                format!("The model and anyone using this server can {does} {there}.")
            );
        }
        let elsewhere = given(&["--tools", "read_file", "--tools-runtime", "docker:x"]);
        assert!(elsewhere.options[0]
            .allows
            .ends_with("read files where --tools-runtime says."));
        // The question shows the value after the sentence.
        assert!(elsewhere.options[1]
            .allows
            .starts_with("The tools run in the place this option names, or "));
        assert!(elsewhere.options[1]
            .allows
            .ends_with("if a request names one."));
        let agent = given(&["--agent"]);
        assert_eq!(agent.names(), ["--agent"]);
        assert!(agent.options[0].allows.ends_with(&format!(
            "change files {there}, and reach other servers through this computer."
        )));
        assert_eq!(
            given(&["--agent", "--tools", "all"]).names(),
            ["--tools", "--agent"]
        );
    }

    #[test]
    fn the_sentence_about_the_tunnel_says_whose_code_opens_it() {
        for (words, code) in [
            (
                &["--connect"][..],
                "whoever has the code that llama-server makes at each start and writes to its log can connect.",
            ),
            (
                &["--connect", "--connect-code", "1234"],
                "whoever has the code given with --connect-code can connect.",
            ),
        ] {
            let needs = given(words);
            assert!(needs.options[0].allows.ends_with(code), "{:?}", needs.options);
        }
    }

    #[test]
    fn mlx_asks_for_code_from_a_model_folder_alone() {
        let needs = mlx_needs(&extra(&["--temp", "0.5", "--trust-remote-code"]));
        assert_eq!(grants(&needs), [MLX_CODE]);
        assert_eq!(needs.options[0].place, "Extra arguments of this setup");
        for words in [
            &["--chat-template", "--trust-remote-code"][..],
            &["--pipeline", "--use-default-chat-template"],
        ] {
            assert_eq!(mlx_needs(&extra(words)), Needs::default());
        }
    }
}
