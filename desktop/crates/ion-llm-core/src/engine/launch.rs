//! Resolved launches. An engine resolves a launch into its program, its
//! arguments grouped by where each came from, and its environment;
//! `assemble` turns that into the command ion runs and the effective-launch
//! record, which holds no secret value.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use super::arguments::managed_flag;
use super::mlx_options;
use super::option_grammar::OptionGrammar;
use crate::launch_policy::{
    ConfigFile, EnvAction, LaunchRecord, Provenance, RecordedArgs, RecordedEnv,
};

/// What a llama-server router sets for its children: the port's presence
/// makes llama-server run as a router child, and the role picks the child's
/// job (llama.cpp tools/server/server-common.h). ion removes both.
pub(crate) const ROUTER_CHILD_VARS: [&str; 2] =
    ["LLAMA_SERVER_ROUTER_PORT", "LLAMA_SERVER_CHILD_ROLE"];

/// How the record shows a secret value.
const REDACTED: &str = "[redacted]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolveMode {
    /// A start: a missing engine key is created.
    Start,
    /// A check without side effects: nothing is created.
    Check,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolveOptions {
    #[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server's resolve reads it
    pub(crate) mode: ResolveMode,
    /// Read the binary's option grammar also when the launch would run no
    /// `--help` (Recommended flags off, a loopback host).
    #[cfg_attr(target_os = "macos", allow(dead_code))] // MLX has no --help grammar
    pub(crate) want_grammar: bool,
    /// Where the settings, presets and engine key the launch reads live.
    pub(crate) root: crate::paths::DataRoot,
    /// A start's preparation deadline: a write that has not begun by then
    /// (the engine key) does not begin, so a caller that timed out sees no
    /// later change. None where the caller bounds the resolve another way.
    #[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server's resolve writes
    pub(crate) deadline: Option<std::time::Instant>,
}

/// A start whose preparation outlived its deadline.
pub(crate) const PREPARE_TIMED_OUT: &str =
    "Engine preparation timed out. Check the engine, model and credential paths before retrying.";

/// The error of a start's preparation that outlived its deadline.
pub(crate) fn prepare_timed_out() -> crate::IonError {
    crate::IonError::upstream(PREPARE_TIMED_OUT.into(), true)
}

/// Refuses a write that would begin at or after `deadline`.
pub(crate) fn before_deadline(deadline: Option<std::time::Instant>) -> crate::IonResult<()> {
    match deadline {
        Some(deadline) if std::time::Instant::now() >= deadline => Err(prepare_timed_out()),
        _ => Ok(()),
    }
}

/// Arguments from one source, in launch order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ArgGroup {
    pub(crate) provenance: Provenance,
    pub(crate) words: Vec<String>,
    /// What the record shows instead of `words`, e.g. placeholders for
    /// values that change on every launch.
    pub(crate) shown: Option<Vec<String>>,
    pub(crate) note: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EnvChange {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux sets a variable (RADV)
    Set(String, String),
    #[cfg_attr(target_os = "macos", allow(dead_code))] // MLX changes no variable
    Remove(String),
}

impl EnvChange {
    pub(crate) fn apply(&self, command: &mut std::process::Command) {
        match self {
            Self::Set(name, value) => {
                command.env(name, value);
            }
            Self::Remove(name) => {
                command.env_remove(name);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum KeyPlan {
    /// The arguments carry their own key, or the engine takes none.
    None,
    /// `--api-key-file` with ion's engine key goes after every other argument.
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    // only llama-server takes it
    Inject(PathBuf),
}

/// A launch before it becomes a command: the program, its arguments grouped
/// by source, and the environment.
#[derive(Clone)]
pub(crate) struct Resolved {
    pub(crate) preset: Option<crate::launch_policy::RecordedPreset>,
    pub(crate) engine: &'static str,
    pub(crate) program: PathBuf,
    /// Where the program came from, e.g. "set in Settings".
    pub(crate) program_source: Option<String>,
    pub(crate) groups: Vec<ArgGroup>,
    /// Where the first Extra-arguments group is, or would be.
    pub(crate) extra_at: usize,
    /// What ion sets and removes in the engine's environment.
    pub(crate) env: Vec<EnvChange>,
    /// The parent's variables the engine reads (`inherited_env`).
    pub(crate) inherited: Vec<(String, String)>,
    /// The config.ini files the engine reads, each with whether it is there.
    pub(crate) config_files: Vec<(PathBuf, bool)>,
    /// Server-log lines on how the launch came about.
    pub(crate) notes: Vec<String>,
    /// Why ion could not limit which web pages may read the engine's
    /// answers, for the server log and the sign-in launcher's.
    pub(crate) pages_warning: Option<&'static str>,
    pub(crate) key: KeyPlan,
    pub(crate) hide_console: bool,
    /// The program's option grammar, when ion read its `--help` and found
    /// one (llama-server only).
    pub(crate) grammar: Option<Arc<OptionGrammar>>,
    /// What `assemble_with` checks proposals against.
    pub(crate) rule: ProposalRule,
    /// The Settings-scope launch policy extension values.
    pub(crate) settings_extensions: crate::launch_policy::ExtensionValues,
}

/// The option list a launch's proposals are checked against.
#[derive(Clone, Copy)]
pub(crate) enum ProposalRule {
    /// The llama-server's option grammar, read from its `--help`.
    #[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server's resolve uses it
    Grammar,
    /// The MLX options ion accepts (`mlx_options`).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only MLX's resolve uses it
    Mlx,
}

/// A launch advisor's proposal as ion applies it, with the extension that
/// made it and the surface version that extension declared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppliedProposal {
    pub(crate) extension_id: String,
    pub(crate) surface_version: u32,
    pub(crate) option: String,
    pub(crate) values: Vec<String>,
    pub(crate) reason: String,
}

/// Why a proposal cannot be checked: the launch has no option grammar for
/// its llama-server.
pub(crate) const NO_OPTION_LIST: &str = "this llama-server's option list is unavailable";

/// A proposal ion cannot apply, and why.
#[derive(Debug)]
pub(crate) struct ProposalError {
    pub(crate) extension_id: String,
    pub(crate) option: String,
    pub(crate) why: &'static str,
}

/// The command to spawn (the caller sets its stdio) and its effective-launch
/// record. The notes for the server log stay in `Resolved`.
#[derive(Debug)]
pub(crate) struct PreparedLaunch {
    pub(crate) command: tokio::process::Command,
    pub(crate) record: LaunchRecord,
    /// The program's option grammar from `Resolved`, for checking the
    /// command's arguments (`net::validate_prepared_command`).
    pub(crate) grammar: Option<Arc<OptionGrammar>>,
    /// The arguments with each word's source and its secrets, for
    /// `option_guard`; without the engine key.
    pub(crate) words: Vec<(Provenance, String)>,
    /// For each proposal `assemble_with` applied, in order, the ion-default
    /// words it replaced, redacted as the record shows them; empty for a
    /// proposal that replaced nothing, and for `assemble`.
    pub(crate) replaced: Vec<Vec<String>>,
}

/// The launch fields whose value a llama-server option sets, each with the
/// option's long name.
const OPTION_FIELDS: [(&str, &str); 3] = [
    ("ctx_size", "--ctx-size"),
    ("n_gpu_layers", "--n-gpu-layers"),
    ("threads", "--threads"),
];

/// The launch field (`ctx_size`, `n_gpu_layers` or `threads`) that `option`
/// sets in `resolved`'s engine, under any of the option's names when ion
/// read the engine's option grammar, else by its long name alone. MLX takes
/// these fields from no option.
pub(crate) fn option_field(resolved: &Resolved, option: &str) -> Option<&'static str> {
    if !matches!(resolved.rule, ProposalRule::Grammar) {
        return None;
    }
    let grammar = resolved.grammar.as_deref();
    OPTION_FIELDS.into_iter().find_map(|(field, long)| {
        let same =
            match grammar.and_then(|grammar| grammar.lookup(long).map(|spec| (grammar, spec))) {
                Some((grammar, spec)) => grammar.lookup(option) == Some(spec),
                None => as_read(option) == long,
            };
        same.then_some(field)
    })
}

/// Every word of `groups`, in launch order.
pub(crate) fn flatten(groups: &[ArgGroup]) -> Vec<String> {
    groups
        .iter()
        .flat_map(|group| group.words.iter().cloned())
        .collect()
}

/// The server-log line for one of `Resolved::notes`, as the launcher and
/// the desktop write it: the note as `decision::shown_inline` shows it, so a
/// path in it stays on the line.
pub(crate) fn note_line(note: &str) -> String {
    format!(
        "[ion] {}",
        crate::launch_policy::decision::shown_inline(&without_url_credentials(note))
    )
}

/// The command `resolved` describes, and its record: each group's `shown`
/// words (else its words) with secret values redacted, the engine key as an
/// ion group, the variables ion sets or removes, then the inherited ones,
/// and the config.ini files.
pub(crate) fn assemble(resolved: &Resolved) -> PreparedLaunch {
    let mut command = tokio::process::Command::new(&resolved.program);
    command.args(flatten(&resolved.groups));
    // A secret option that ends one group takes its value from the next.
    let mut pending = false;
    let known = |word: &str| known_option(resolved, word);
    let mut args: Vec<RecordedArgs> = resolved
        .groups
        .iter()
        .map(|group| RecordedArgs {
            provenance: group.provenance,
            words: redact(
                group.shown.as_deref().unwrap_or(&group.words),
                &mut pending,
                &known,
            ),
            note: group.note.as_deref().map(without_url_credentials),
        })
        .collect();
    if let KeyPlan::Inject(path) = &resolved.key {
        command.arg("--api-key-file").arg(path);
        args.push(RecordedArgs {
            provenance: Provenance::Ion,
            words: redact(
                &["--api-key-file".to_string(), path.display().to_string()],
                &mut pending,
                &known,
            ),
            note: Some("engine key".into()),
        });
    }
    let mut env = Vec::new();
    for change in &resolved.env {
        change.apply(command.as_std_mut());
        match change {
            EnvChange::Set(name, value) => {
                env.push(RecordedEnv::new(
                    name,
                    EnvAction::Set,
                    Some(shown_value(name, value)),
                ));
            }
            EnvChange::Remove(name) => {
                env.push(RecordedEnv::new(name, EnvAction::Removed, None));
            }
        }
    }
    env.extend(resolved.inherited.iter().map(|(name, value)| {
        RecordedEnv::new(name, EnvAction::Inherited, Some(shown_value(name, value)))
    }));
    if resolved.hide_console {
        crate::process::hide_console(command.as_std_mut());
    }
    let record = LaunchRecord {
        preset: resolved.preset.clone(),
        engine: resolved.engine.into(),
        program: resolved.program.display().to_string(),
        program_source: resolved
            .program_source
            .as_deref()
            .map(without_url_credentials),
        args,
        env,
        config_files: resolved
            .config_files
            .iter()
            .map(|(path, present)| ConfigFile::new(path.display().to_string(), *present))
            .collect(),
    };
    PreparedLaunch {
        command,
        record,
        grammar: resolved.grammar.clone(),
        words: resolved
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .words
                    .iter()
                    .map(|word| (group.provenance, word.clone()))
            })
            .collect(),
        replaced: Vec::new(),
    }
}

/// `assemble` with each proposal inserted, in order, before the Extra
/// arguments as its own `Extension` group, noted with its extension and
/// reason; or why the first proposal that cannot be applied cannot. A
/// proposal that replaces ion defaults (`check_proposal`) removes their
/// groups, and its note names the words it replaces.
pub(crate) fn assemble_with(
    resolved: &Resolved,
    proposals: &[AppliedProposal],
) -> Result<PreparedLaunch, ProposalError> {
    let mut with = resolved.clone();
    let mut at = with.extra_at.min(with.groups.len());
    let mut replaced_words = Vec::with_capacity(proposals.len());
    for proposal in proposals {
        let replaced = check_proposal(&with, proposal).map_err(|why| ProposalError {
            extension_id: proposal.extension_id.clone(),
            option: proposal.option.clone(),
            why,
        })?;
        let mut note = format!("{}: {}", proposal.extension_id, proposal.reason);
        let mut replaces = Vec::new();
        // Highest first, so the earlier indices stay valid.
        for index in replaced.into_iter().rev() {
            let group = with.groups.remove(index);
            replaces.splice(0..0, group.words.iter().map(|word| redacted_word(word)));
            note.push_str(&format!(
                " (replaces ion default {})",
                group.words.join(" ")
            ));
            if index < at {
                at -= 1;
            }
            if index < with.extra_at {
                with.extra_at -= 1;
            }
        }
        let words = std::iter::once(&proposal.option)
            .chain(&proposal.values)
            .cloned()
            .collect();
        let group = ArgGroup {
            provenance: Provenance::Extension,
            words,
            shown: None,
            note: Some(note),
        };
        with.groups.insert(at, group);
        at += 1;
        with.extra_at += 1;
        replaced_words.push(replaces);
    }
    let mut prepared = assemble(&with);
    prepared.replaced = replaced_words;
    Ok(prepared)
}

/// Why `proposal` cannot join `resolved`'s arguments, checked in this order:
/// the llama-server's option list is missing; the engine does not take the
/// option; ion manages it; the arguments already set it, under any of its
/// names (MLX: the exact name or `name=`); llama-server would also read it
/// from an inherited variable, whose value the command line would override:
/// its own, or for a `LLAMA_ARG_<X>` variable also `LLAMA_ARG_NO_<X>`, which
/// llama.cpp reads as the option turned off; it has the wrong number of
/// values.
///
/// An option the arguments already set is allowed only for an advisor that
/// declares surface version 3 or later, and only when every group setting it
/// is an ion default that holds just that option and its values. Those
/// groups' indices are the `Ok` value, for `assemble_with` to replace; for
/// any other proposal it is empty.
fn check_proposal(
    resolved: &Resolved,
    proposal: &AppliedProposal,
) -> Result<Vec<usize>, &'static str> {
    let option = proposal.option.as_str();
    // The groups that set the option, given which words set it and its arity.
    let setting = |sets: &dyn Fn(&str) -> bool| -> Vec<usize> {
        resolved
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| group.words.iter().any(|word| sets(word)))
            .map(|(index, _)| index)
            .collect()
    };
    let (arity, replaced) = match resolved.rule {
        ProposalRule::Grammar => {
            let grammar = resolved.grammar.as_deref().ok_or(NO_OPTION_LIST)?;
            let spec = grammar
                .lookup(option)
                .ok_or("not an option of this engine")?;
            if spec.names.iter().any(|name| ion_manages(name)) {
                return Err("managed by ion");
            }
            // llama.cpp advertises its old and new load-mode controls on separate rows.
            if spec
                .names
                .iter()
                .any(|name| super::advanced::load_option(name))
                && resolved.groups.iter().any(|group| {
                    group.provenance == Provenance::Launch
                        && group
                            .words
                            .iter()
                            .any(|word| super::advanced::load_option(word))
                })
            {
                return Err("already set by this launch");
            }
            // The engine would download the file an address names into the launch's
            // picture file, and that option is on a row of its own too.
            if spec
                .names
                .iter()
                .any(|name| super::picture_file::source_option(name))
                && resolved.groups.iter().any(|group| {
                    group.provenance == Provenance::Launch
                        && group.words.iter().any(|word| word == "--mmproj")
                })
            {
                return Err("already set by this launch");
            }
            let sets = |word: &str| grammar.lookup(word) == Some(spec);
            let replaced = replaceable(resolved, proposal, &setting(&sets), &sets, spec.arity)?;
            let inherited = |env: &str| resolved.inherited.iter().any(|(name, _)| name == env);
            let negated = |env: &str| {
                env.strip_prefix("LLAMA_ARG_")
                    .is_some_and(|rest| inherited(&format!("LLAMA_ARG_NO_{rest}")))
            };
            if spec
                .env
                .as_deref()
                .is_some_and(|env| inherited(env) || negated(env))
            {
                return Err("already set by this launch's environment");
            }
            (spec.arity, replaced)
        }
        ProposalRule::Mlx => {
            if ion_manages(option) {
                return Err("managed by ion");
            }
            let arity = mlx_options::arity(option).ok_or("not an option of this engine")?;
            let sets = |word: &str| {
                word.strip_prefix(option)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
            };
            (
                arity,
                replaceable(resolved, proposal, &setting(&sets), &sets, arity)?,
            )
        }
    };
    if proposal.values.len() != usize::from(arity) {
        return Err("wrong number of values");
    }
    Ok(replaced)
}

/// `setting`, the groups that set the proposed option, when the proposal may
/// replace them: none do, or the advisor declares a surface version that
/// replaces ion defaults and each is an ion default holding only the option
/// (`sets` its first word) and its `arity` values, or one `option=value`
/// word. Otherwise the option is already set by this launch.
fn replaceable(
    resolved: &Resolved,
    proposal: &AppliedProposal,
    setting: &[usize],
    sets: &dyn Fn(&str) -> bool,
    arity: u8,
) -> Result<Vec<usize>, &'static str> {
    let only_the_option = |group: &ArgGroup| {
        group.provenance == Provenance::IonDefault
            && group.words.first().is_some_and(|first| {
                sets(first)
                    && group.words.len()
                        == if first.contains('=') {
                            1
                        } else {
                            1 + usize::from(arity)
                        }
            })
    };
    if setting.is_empty()
        || (proposal.surface_version >= crate::launch_policy::REPLACES_ION_DEFAULTS
            && setting
                .iter()
                .all(|&index| only_the_option(&resolved.groups[index])))
    {
        Ok(setting.to_vec())
    } else {
        Err("already set by this launch")
    }
}

/// The launch `view` describes, taken from its record, grammar and engine,
/// for previewing proposals on a view ion did not assemble itself: each
/// recorded argument group as a group (the engine key among them), with the
/// Extra arguments found by their sources, and the recorded variables.
pub(crate) fn resolved_from_view(view: &crate::launch_policy::LaunchView) -> Resolved {
    let record = &view.record;
    let groups: Vec<ArgGroup> = record
        .args
        .iter()
        .map(|group| ArgGroup {
            provenance: group.provenance,
            words: group.words.clone(),
            shown: None,
            note: group.note.clone(),
        })
        .collect();
    let extra = |group: &ArgGroup| {
        matches!(
            group.provenance,
            Provenance::ExtraArgsSettings | Provenance::ExtraArgsLaunch
        )
    };
    // ion's engine key follows every other group, Extra arguments included.
    let key = |group: &ArgGroup| {
        group.provenance == Provenance::Ion && group.note.as_deref() == Some("engine key")
    };
    let extra_at = groups
        .iter()
        .position(extra)
        .or_else(|| {
            groups
                .last()
                .filter(|group| key(group))
                .map(|_| groups.len() - 1)
        })
        .unwrap_or(groups.len());
    let mlx = view.engine == "mlx";
    Resolved {
        preset: record.preset.clone(),
        engine: if mlx { "mlx" } else { "llamacpp" },
        program: PathBuf::from(&record.program),
        program_source: record.program_source.clone(),
        groups,
        extra_at,
        env: record
            .env
            .iter()
            .filter_map(|var| match var.action {
                EnvAction::Set => Some(EnvChange::Set(
                    var.name.clone(),
                    var.value.clone().unwrap_or_default(),
                )),
                EnvAction::Removed => Some(EnvChange::Remove(var.name.clone())),
                _ => None,
            })
            .collect(),
        inherited: record
            .env
            .iter()
            .filter(|var| var.action == EnvAction::Inherited)
            .map(|var| (var.name.clone(), var.value.clone().unwrap_or_default()))
            .collect(),
        config_files: record
            .config_files
            .iter()
            .map(|file| (PathBuf::from(&file.path), file.present))
            .collect(),
        notes: Vec::new(),
        pages_warning: None,
        key: KeyPlan::None,
        hide_console: false,
        grammar: view.grammar.clone(),
        rule: if mlx {
            ProposalRule::Mlx
        } else {
            ProposalRule::Grammar
        },
        settings_extensions: view.settings.clone(),
    }
}

/// Whether ion sets `option` itself: the model, host and port
/// (`arguments::managed_flag`, which covers MLX's `--model`, `--host` and
/// `--port`), the engine key and the web pages that may read the answers,
/// also where the engine lacks that option and the launch leaves it out.
fn ion_manages(option: &str) -> bool {
    managed_flag(option).is_some()
        || matches!(option, "--api-key" | "--api-key-file")
        || super::origins::is_option(option)
}

/// `word` on its own as the record shows it: a secret option's `=` form, or
/// one with its value glued on, keeps the option and hides the value (see
/// `redact`); only a key option counts as an option of its own.
pub(crate) fn redacted_word(word: &str) -> String {
    // `redact` gives one word for each word.
    redact(&[word.to_string()], &mut false, &key_option).concat()
}

/// `words` with each secret value redacted: the word after `--api-key`,
/// `--hf-token` or `-hft`, also when that word is one of these options (the
/// word after it is then hidden too); the value of their `<option>=<value>`
/// form; and a value glued to one of them, as in `--api-keyVALUE`, unless
/// `known` says the word, up to any `=`, is an option of its own, such as
/// `--api-key-file`. Both forms keep the option as written. Every other
/// word keeps only the user information of its URLs redacted
/// (`without_url_credentials`). `pending` is set while such an option still
/// waits for its value.
fn redact(words: &[String], pending: &mut bool, known: &dyn Fn(&str) -> bool) -> Vec<String> {
    words
        .iter()
        .map(|word| {
            if *pending {
                *pending = secret_option(word);
                return REDACTED.to_string();
            }
            // A malformed option may still contain a credential. Hide the
            // entire word when a secret option/value is embedded in it.
            let normalized = word.replace('_', "-");
            if SECRET_OPTIONS.iter().any(|option| {
                normalized.match_indices(option).any(|(at, _)| {
                    if at == 0 {
                        return false;
                    }
                    let suffix = &word[at..];
                    glued_secret(suffix, known).is_some() || secret_option(suffix)
                })
            }) {
                return REDACTED.to_string();
            }
            match word.split_once('=') {
                Some((option, _)) if secret_option(option) => format!("{option}={REDACTED}"),
                _ => match glued_secret(word, known) {
                    Some(option) => format!("{option}{REDACTED}"),
                    None => {
                        *pending = secret_option(word);
                        without_url_credentials(word)
                    }
                },
            }
        })
        .collect()
}

/// The longest secret option `word` starts with, as `word` writes it, when
/// more text follows it and `known` does not take the word, up to any `=`,
/// for an option of its own.
fn glued_secret<'a>(word: &'a str, known: &dyn Fn(&str) -> bool) -> Option<&'a str> {
    // `read` has `word`'s length: '_' and '-' are one byte each.
    let read = as_read(word);
    let length = SECRET_OPTIONS
        .into_iter()
        .filter(|option| read.starts_with(option))
        .map(str::len)
        .max()?;
    let name = word.split_once('=').map_or(word, |(name, _)| name);
    (word.len() > length && !known(name)).then(|| &word[..length])
}

/// Whether `word` names an option of `resolved`'s engine exactly: a key
/// option, or an option in the binary's option grammar when ion read one.
fn known_option(resolved: &Resolved, word: &str) -> bool {
    key_option(word)
        || resolved
            .grammar
            .as_deref()
            .is_some_and(|grammar| grammar.lookup(word).is_some())
}

/// Whether `word` is one of the key check's key options (`net::KEY_OPTIONS`).
fn key_option(word: &str) -> bool {
    crate::net::KEY_OPTIONS.contains(&as_read(word).as_str())
}

/// `word` as llama.cpp reads an option's name: `_` counts as `-` in a word
/// that starts with `--`, so `--api_key` is `--api-key`.
pub(crate) fn as_read(word: &str) -> String {
    if word.starts_with("--") {
        word.replace('_', "-")
    } else {
        word.to_string()
    }
}

/// `text` with the user information of each URL in it redacted:
/// `scheme://userinfo@` becomes `scheme://[redacted]@`, whether or not the
/// user information holds a `:`. A URL's authority runs from `://` to the
/// next `/`, `?`, `#`, whitespace or the end, or to where the next URL's
/// scheme (its run of letters, digits, `+`, `-` and `.`) begins, whichever
/// comes first, so each URL of a list such as `a://h,b://u:p@h` is
/// scanned. Its user information runs to the last `@` in the authority, so
/// a `,`, `;` or `@` in it stays hidden. Scheme-relative URLs are treated
/// the same way. Ambiguous malformed credentials and percent-encoded
/// credential URLs hide the whole value; decoding is bounded to eight passes.
pub(crate) fn without_url_credentials(text: &str) -> String {
    // Inspect nested percent encoding without exposing a decoded secret in
    // the record. Bound the work; deeper encoding is hidden conservatively.
    let mut decoded = text.to_string();
    for _ in 0..8 {
        let bytes = decoded.as_bytes();
        let mut next = Vec::with_capacity(bytes.len());
        let mut at = 0;
        let mut changed = false;
        while at < bytes.len() {
            if bytes[at] == b'%' && at + 2 < bytes.len() {
                if let (Some(a), Some(b)) = (
                    (bytes[at + 1] as char).to_digit(16),
                    (bytes[at + 2] as char).to_digit(16),
                ) {
                    next.push((a * 16 + b) as u8);
                    at += 3;
                    changed = true;
                    continue;
                }
            }
            next.push(bytes[at]);
            at += 1;
        }
        if !changed {
            return without_plain_url_credentials(text);
        }
        decoded = String::from_utf8_lossy(&next).into_owned();
        if without_plain_url_credentials(&decoded) != decoded {
            return REDACTED.to_string();
        }
    }
    REDACTED.to_string()
}

fn without_plain_url_credentials(text: &str) -> String {
    let scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("//") {
        let start = at + "//".len();
        shown.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace())
            .unwrap_or(tail.len());
        let end = match tail.find("://") {
            Some(next) if next < end => tail[..next].trim_end_matches(scheme).len(),
            _ => end,
        };
        // Invalid user information can contain a path/query delimiter or
        // whitespace. If it looks like user:password but ends after that
        // delimiter, hide the whole value rather than guess its boundaries.
        if tail[..end].contains(':') && tail.find('@').is_some_and(|host| host >= end) {
            return REDACTED.to_string();
        }
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(host) => {
                shown.push_str(REDACTED);
                shown.push_str(&authority[host..]);
            }
            None => shown.push_str(authority),
        }
        rest = &tail[end..];
    }
    shown.push_str(rest);
    shown
}

/// The options whose value is a secret, as llama.cpp names them: the record
/// hides their values, also when glued to one, and the key check's messages
/// cut a word glued to one, as to one of its key options (`net::KEY_OPTIONS`).
pub(crate) const SECRET_OPTIONS: [&str; 5] = [
    "--api-key",
    "--hf-token",
    "-hft",
    "--mcp-servers-json",
    "--connect-code",
];

/// Whether `option` is one of `SECRET_OPTIONS`, as llama.cpp reads it
/// (`as_read`).
fn secret_option(option: &str) -> bool {
    SECRET_OPTIONS.contains(&as_read(option).as_str())
}

/// A variable's value, redacted when its name says it holds a secret, and
/// otherwise with the user information of its URLs redacted.
fn shown_value(name: &str, value: &str) -> String {
    let name = name.to_uppercase();
    if [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "MCP_SERVERS_JSON",
        "CONNECT_CODE",
    ]
    .into_iter()
    .any(|word| name.contains(word))
    {
        REDACTED.to_string()
    } else {
        without_url_credentials(value)
    }
}

/// The parent's variables `engine` reads, sorted by name: for llama.cpp
/// `LLAMA_ARG_*`, `GGML_*`, `HF_*`, `LLAMA_API_KEY`, `CUDA_VISIBLE_DEVICES`
/// `HIP_VISIBLE_DEVICES` and `MTMD_BACKEND_DEVICE`; for MLX `HF_*` and
/// `MLX_*`. Never the router-child variables, which ion removes. On Windows,
/// names are matched and recorded in uppercase, so their spelling does not
/// change the launch fingerprint or hide an existing value from a proposal.
pub(crate) fn inherited_env(
    engine: &str,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(String, String)> {
    inherited_env_for(engine, vars, cfg!(windows))
}

fn inherited_env_for(
    engine: &str,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    windows: bool,
) -> Vec<(String, String)> {
    let reads = |name: &str| match engine {
        "llamacpp" => {
            ["LLAMA_ARG_", "GGML_", "HF_"]
                .into_iter()
                .any(|prefix| name.starts_with(prefix))
                || matches!(
                    name,
                    "LLAMA_API_KEY"
                        | "CUDA_VISIBLE_DEVICES"
                        | "HIP_VISIBLE_DEVICES"
                        | "MTMD_BACKEND_DEVICE"
                )
        }
        "mlx" => name.starts_with("HF_") || name.starts_with("MLX_"),
        _ => false,
    };
    let mut kept: Vec<(String, String)> = vars
        .into_iter()
        .map(|(name, value)| {
            let name = name.to_string_lossy();
            let name = if windows {
                name.to_ascii_uppercase()
            } else {
                name.into_owned()
            };
            (name, value.to_string_lossy().into_owned())
        })
        .filter(|(name, _)| reads(name) && !ROUTER_CHILD_VARS.contains(&name.as_str()))
        .collect();
    kept.sort_by(|a, b| a.0.cmp(&b.0));
    kept
}

/// The config.ini files llama.cpp applies before its environment and
/// command line, in its order: on Windows `%PROGRAMDATA%` then `%APPDATA%`,
/// elsewhere `/etc` then `$XDG_CONFIG_HOME` (or `$HOME/.config`), each with
/// `llama.cpp/config.ini`. As in llama.cpp, an empty variable counts as unset.
#[cfg_attr(target_os = "macos", allow(dead_code))] // MLX reads no config.ini
pub(crate) fn llama_config_candidates(
    windows: bool,
    var: impl Fn(&str) -> Option<OsString>,
) -> Vec<PathBuf> {
    let dir = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let config = |dir: PathBuf| dir.join("llama.cpp").join("config.ini");
    if windows {
        ["PROGRAMDATA", "APPDATA"]
            .into_iter()
            .filter_map(dir)
            .map(config)
            .collect()
    } else {
        let user = dir("XDG_CONFIG_HOME").or_else(|| dir("HOME").map(|home| home.join(".config")));
        std::iter::once(PathBuf::from("/etc/llama.cpp/config.ini"))
            .chain(user.map(config))
            .collect()
    }
}

/// `llama_config_candidates` of this process, each with whether it is there.
#[cfg(not(target_os = "macos"))]
pub(crate) fn llama_config_files() -> Vec<(PathBuf, bool)> {
    llama_config_candidates(cfg!(windows), |name| std::env::var_os(name))
        .into_iter()
        .map(|path| {
            let present = path.is_file();
            (path, present)
        })
        .collect()
}

/// A server-log note for each router-child variable that is set; ion
/// removes them from every llama-server it starts.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server reads them
pub(crate) fn router_child_notes(var: impl Fn(&str) -> Option<OsString>) -> Vec<String> {
    let [port, role] = ROUTER_CHILD_VARS;
    [
        (port, "it would make llama-server run as a router child"),
        (role, "llama-server reads it as a router child's role"),
    ]
    .into_iter()
    .filter(|&(name, _)| var(name).is_some())
    .map(|(name, why)| format!("Removed {name} from the engine environment; {why}."))
    .collect()
}

#[cfg(test)]
pub(crate) fn test_resolved() -> Resolved {
    let group = |provenance, words: &[&str]| ArgGroup {
        provenance,
        words: words.iter().map(|w| w.to_string()).collect(),
        shown: None,
        note: None,
    };
    Resolved {
        preset: None,
        engine: "llamacpp",
        program: PathBuf::from("/opt/engine/llama-server"),
        program_source: Some("set in Settings".into()),
        groups: vec![
            group(
                Provenance::Ion,
                &[
                    "--model",
                    "/m/x.gguf",
                    "--host",
                    "127.0.0.1",
                    "--port",
                    "8080",
                ],
            ),
            group(Provenance::Settings, &["--ctx-size", "32768"]),
            group(
                Provenance::ExtraArgsLaunch,
                &["--alias", "x", "--api-key", "sk-test-value"],
            ),
        ],
        extra_at: 2,
        env: vec![
            EnvChange::Set("AMD_VULKAN_ICD".into(), "RADV".into()),
            EnvChange::Remove("LLAMA_SERVER_ROUTER_PORT".into()),
        ],
        inherited: vec![
            ("HF_TOKEN".into(), "hf_test".into()),
            ("LLAMA_ARG_CTX_SIZE".into(), "4096".into()),
        ],
        config_files: vec![(PathBuf::from("/etc/llama.cpp/config.ini"), false)],
        notes: vec!["llama-server: /opt/engine/llama-server (set in Settings)".into()],
        pages_warning: None,
        key: KeyPlan::Inject(PathBuf::from("/data/engine.key")),
        hide_console: true,
        grammar: None,
        rule: ProposalRule::Grammar,
        settings_extensions: Default::default(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch_policy::fingerprint;
    pub(super) fn args(c: &tokio::process::Command) -> Vec<String> {
        c.as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }
    #[test]
    fn assembly_keeps_launch_order_and_records_sources_without_secrets() {
        let launch = assemble(&test_resolved());
        assert_eq!(
            args(&launch.command),
            [
                "--model",
                "/m/x.gguf",
                "--host",
                "127.0.0.1",
                "--port",
                "8080",
                "--ctx-size",
                "32768",
                "--alias",
                "x",
                "--api-key",
                "sk-test-value",
                "--api-key-file",
                "/data/engine.key"
            ]
        );
        assert!(launch
            .command
            .as_std()
            .get_envs()
            .any(|(k, v)| k == "LLAMA_SERVER_ROUTER_PORT" && v.is_none()));
        assert_eq!(
            launch
                .record
                .args
                .iter()
                .map(|g| g.provenance)
                .collect::<Vec<_>>(),
            [
                Provenance::Ion,
                Provenance::Settings,
                Provenance::ExtraArgsLaunch,
                Provenance::Ion
            ]
        );
        assert_eq!(
            launch.record.args[2].words,
            ["--alias", "x", "--api-key", "[redacted]"]
        );
        let json = serde_json::to_string(&launch.record).unwrap();
        assert!(
            !json.contains("sk-test-value") && !json.contains("hf_test"),
            "{json}"
        );
        assert!(
            json.contains(r#"{"name":"LLAMA_ARG_CTX_SIZE","action":"inherited","value":"4096"}"#),
            "{json}"
        );
        assert!(launch
            .record
            .log_lines()
            .iter()
            .all(|l| !l.contains("sk-test-value")));
        let mut r = test_resolved(); // llama.cpp reads `--api_key` as `--api-key`
        r.groups[2].words.extend([
            "--api_key".to_string(),
            "sk-underscore".into(),
            "--hf_token=hf_underscore".into(),
        ]);
        let launch = assemble(&r);
        let json = serde_json::to_string(&launch.record).unwrap();
        assert!(
            !json.contains("sk-underscore")
                && !json.contains("hf_underscore")
                && json.contains("--hf_token=[redacted]"),
            "{json}"
        );
        assert!(launch
            .record
            .log_lines()
            .iter()
            .all(|l| !l.contains("sk-underscore") && !l.contains("hf_underscore")));
    }
    /// The JSON of MCP servers and the code of `--connect` can open other
    /// accounts and this server: no record or log line shows them.
    #[test]
    fn mcp_json_and_the_connect_code_stay_out_of_the_record() {
        let mut r = test_resolved();
        r.groups[2].words.extend([
            "--mcp-servers-json".to_string(),
            r#"{"env":{"KEY":"canary-1"}}"#.into(),
            "--mcp_servers_json={canary-2}".into(),
            "--connect-code".into(),
            "canary-3".into(),
        ]);
        for name in ["LLAMA_ARG_MCP_SERVERS_JSON", "LLAMA_ARG_CONNECT_CODE"] {
            r.inherited.push((name.into(), "canary-4".into()));
        }
        let launch = assemble(&r);
        let json = serde_json::to_string(&launch.record).unwrap();
        assert!(json.contains("--mcp-servers-json") && json.contains("LLAMA_ARG_CONNECT_CODE"));
        assert!(!json.contains("canary"), "{json}");
        let lines = launch.record.log_lines();
        assert!(
            lines.iter().all(|line| !line.contains("canary")),
            "{lines:?}"
        );
    }

    #[test]
    fn preset_membership_changes_neither_command_nor_stop_identity() {
        let baseline = test_resolved();
        let mut annotated = baseline.clone();
        annotated.preset = Some(crate::launch_policy::RecordedPreset {
            id: "fixture".into(),
            name: "Fixture".into(),
            fields: vec!["host".into()],
        });
        let before = assemble(&baseline);
        let after = assemble(&annotated);
        assert_eq!(
            before.command.as_std().get_args().collect::<Vec<_>>(),
            after.command.as_std().get_args().collect::<Vec<_>>()
        );
        let none = Default::default();
        assert_eq!(
            crate::launch_policy::stop_record::launch_fingerprint(&before.record, &none, &none),
            crate::launch_policy::stop_record::launch_fingerprint(&after.record, &none, &none)
        );
        assert!(serde_json::to_value(before.record)
            .unwrap()
            .get("preset")
            .is_none());
    }

    #[test]
    fn fingerprints_follow_the_record_and_ignore_shown_placeholders() {
        let base = assemble(&test_resolved()).record;
        assert_eq!(fingerprint(&base).len(), 16);
        let mut changed = test_resolved();
        changed.groups[1].words[1] = "16384".into();
        assert_ne!(fingerprint(&base), fingerprint(&assemble(&changed).record));
        let mut one = test_resolved();
        one.groups[0] = ArgGroup {
            provenance: Provenance::Ion,
            words: vec!["-u".into(), "4242".into()],
            shown: Some(vec!["-u".into(), "[pid]".into()]),
            note: None,
        };
        let mut other = one.clone();
        other.groups[0].words[1] = "4343".into();
        assert_eq!(
            fingerprint(&assemble(&one).record),
            fingerprint(&assemble(&other).record)
        );
    }
    #[test]
    fn config_files_inherited_variables_and_router_notes() {
        let vars = |n: &str| match n {
            "PROGRAMDATA" => Some(OsString::from(r"C:\ProgramData")),
            "HOME" => Some(OsString::from("/home/u")),
            _ => None,
        };
        assert_eq!(
            llama_config_candidates(true, vars),
            [PathBuf::from(r"C:\ProgramData")
                .join("llama.cpp")
                .join("config.ini")]
        );
        assert_eq!(
            llama_config_candidates(false, vars),
            [
                PathBuf::from("/etc/llama.cpp/config.ini"),
                PathBuf::from("/home/u/.config/llama.cpp/config.ini")
            ]
        );
        let env = [
            ("LLAMA_ARG_N_GPU_LAYERS", "10"),
            ("PATH", "/bin"),
            ("GGML_X", "1"),
            ("HF_HOME", "/h"),
            ("MLX_Y", "2"),
            ("CUDA_VISIBLE_DEVICES", "0"),
            ("LLAMA_SERVER_ROUTER_PORT", "1"),
            ("LLAMA_API_KEY", "k"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let names = |engine| {
            inherited_env(engine, env.clone())
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("llamacpp"),
            [
                "CUDA_VISIBLE_DEVICES",
                "GGML_X",
                "HF_HOME",
                "LLAMA_API_KEY",
                "LLAMA_ARG_N_GPU_LAYERS"
            ]
        );
        assert_eq!(names("mlx"), ["HF_HOME", "MLX_Y"]);
        assert_eq!(router_child_notes(|n| (n == "LLAMA_SERVER_CHILD_ROLE").then(|| OsString::from("measure"))),
            ["Removed LLAMA_SERVER_CHILD_ROLE from the engine environment; llama-server reads it as a router child's role."]);
    }
    #[test]
    fn a_proposals_launch_field_is_found_under_any_of_its_names() {
        let mut resolved = test_resolved();
        assert_eq!(
            option_field(&resolved, "--ctx-size"),
            Some("ctx_size"),
            "without a grammar, the long name"
        );
        assert_eq!(option_field(&resolved, "-c"), None);
        resolved.grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .map(Arc::new);
        for (option, field) in [
            ("-c", Some("ctx_size")),
            ("--ctx-size", Some("ctx_size")),
            ("-ngl", Some("n_gpu_layers")),
            ("--gpu-layers", Some("n_gpu_layers")),
            ("--threads", Some("threads")),
            ("--parallel", None),
            ("--n-gpu-layers-draft", None),
        ] {
            assert_eq!(option_field(&resolved, option), field, "{option}");
        }
        resolved.rule = ProposalRule::Mlx;
        assert_eq!(
            option_field(&resolved, "--ctx-size"),
            None,
            "MLX takes no such field from an option"
        );
    }
    #[test]
    fn windows_environment_names_are_canonical_but_unix_names_remain_case_sensitive() {
        let env = [
            ("llama_arg_n_parallel", "4"),
            ("gGmL_test", "1"),
            ("hf_token", "secret"),
            ("llama_api_key", "secret"),
            ("cuda_visible_devices", "0"),
            ("hip_visible_devices", "1"),
            ("mtmd_backend_device", "Vulkan0"),
            ("mlx_test", "2"),
            ("llama_server_router_port", "1234"),
            ("llama_server_child_role", "measure"),
            ("PATH", "/bin"),
            ("MTMD_BACKEND_DEVICE", "Vulkan1"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        // A real Windows environment has just one value for differently cased
        // spellings of a name; exclude the uppercase Unix control below.
        let windows = inherited_env_for("llamacpp", env[..11].to_vec(), true);
        let names: Vec<_> = windows.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "CUDA_VISIBLE_DEVICES",
                "GGML_TEST",
                "HF_TOKEN",
                "HIP_VISIBLE_DEVICES",
                "LLAMA_API_KEY",
                "LLAMA_ARG_N_PARALLEL",
                "MTMD_BACKEND_DEVICE"
            ]
        );
        assert_eq!(
            inherited_env_for("llamacpp", env.clone(), false),
            [("MTMD_BACKEND_DEVICE".into(), "Vulkan1".into())]
        );
        assert_eq!(
            inherited_env_for("mlx", env.clone(), true),
            [
                ("HF_TOKEN".into(), "secret".into()),
                ("MLX_TEST".into(), "2".into())
            ]
        );
        assert!(inherited_env_for("mlx", env, false).is_empty());

        let mut resolved = test_resolved();
        resolved.inherited = windows;
        resolved.grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .map(Arc::new);
        let record = assemble(&resolved).record;
        assert!(record
            .env
            .iter()
            .any(|v| v.name == "MTMD_BACKEND_DEVICE" && v.value.as_deref() == Some("Vulkan0")));
        for name in ["HF_TOKEN", "LLAMA_API_KEY"] {
            assert!(record
                .env
                .iter()
                .any(|v| v.name == name && v.value.as_deref() == Some(REDACTED)));
        }
        let proposal = AppliedProposal {
            extension_id: "example.test".into(),
            surface_version: 2,
            option: "--parallel".into(),
            values: vec!["2".into()],
            reason: "test".into(),
        };
        assert_eq!(
            check_proposal(&resolved, &proposal),
            Err("already set by this launch's environment")
        );
    }
    #[test]
    fn no_extension_adds_a_second_name_to_a_named_model() {
        let mut resolved = test_resolved();
        resolved.grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .map(Arc::new);
        resolved.groups.pop();
        let propose = |resolved: &Resolved, option: &str| {
            let proposal = AppliedProposal {
                extension_id: "example.test".into(),
                surface_version: 2,
                option: option.into(),
                values: vec!["second".into()],
                reason: "test".into(),
            };
            check_proposal(resolved, &proposal).map(|_| ())
        };
        for option in ["--alias", "-a"] {
            assert_eq!(propose(&resolved, option), Ok(()));
        }
        resolved.groups.push(ArgGroup {
            provenance: Provenance::Launch,
            words: vec!["--alias".into(), "first".into()],
            shown: None,
            note: None,
        });
        for option in ["--alias", "-a"] {
            assert!(propose(&resolved, option).is_err(), "{option}");
        }
    }
    #[test]
    fn no_extension_sets_a_thinking_or_repeated_text_option_that_this_launch_sets() {
        let mut open = test_resolved();
        open.grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .map(Arc::new);
        for (set, value, proposed) in [
            ("--reasoning", "off", &["--reasoning", "-rea"][..]),
            ("--reasoning-budget", "20", &["--reasoning-budget"]),
            ("--spec-type", "ngram-mod", &["--spec-type"]),
        ] {
            let mut taken = open.clone();
            taken.groups.push(ArgGroup {
                provenance: Provenance::Launch,
                words: vec![set.into(), value.into()],
                shown: None,
                note: None,
            });
            for option in proposed {
                let proposal = AppliedProposal {
                    extension_id: "example.test".into(),
                    surface_version: 2,
                    option: option.to_string(),
                    values: vec!["0".into()],
                    reason: "test".into(),
                };
                assert!(check_proposal(&open, &proposal).is_ok(), "{option}");
                assert_eq!(
                    check_proposal(&taken, &proposal),
                    Err("already set by this launch"),
                    "{option}"
                );
            }
        }
    }
    #[test]
    fn no_extension_names_a_picture_file_source_beside_this_launchs_file() {
        let mut open = test_resolved();
        open.grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .map(Arc::new);
        let mut taken = open.clone();
        taken.groups.push(ArgGroup {
            provenance: Provenance::Launch,
            words: vec!["--mmproj".into(), "/m/p.gguf".into()],
            shown: None,
            note: None,
        });
        for (option, values) in [
            ("--mmproj", 1),
            ("-mm", 1),
            ("--mmproj-url", 1),
            ("-mmu", 1),
            ("--mmproj-auto", 0),
            ("--no-mmproj", 0),
            ("--no-mmproj-auto", 0),
        ] {
            let proposal = AppliedProposal {
                extension_id: "example.test".into(),
                surface_version: 3,
                option: option.into(),
                values: vec!["x".into(); values],
                reason: "test".into(),
            };
            assert!(check_proposal(&open, &proposal).is_ok(), "{option}");
            assert_eq!(
                check_proposal(&taken, &proposal),
                Err("already set by this launch"),
                "{option}"
            );
        }
        // Where the file is placed stays the extension's to propose.
        let placed = AppliedProposal {
            extension_id: "example.test".into(),
            surface_version: 3,
            option: "--no-mmproj-offload".into(),
            values: vec![],
            reason: "test".into(),
        };
        assert!(check_proposal(&taken, &placed).is_ok());
    }
    #[test]
    fn log_lines_keep_one_entry_per_line_and_redaction_crosses_groups() {
        let mut r = test_resolved();
        r.groups[1].words.push("--api-key".into()); // its value starts the next group
        r.groups[2].words = [
            "sk-next-group",
            "--alias",
            "two words",
            "--chat-template",
            "a\nb",
        ]
        .map(String::from)
        .into();
        r.inherited
            .push(("LLAMA_ARG_CHAT_TEMPLATE".into(), "{{ a }}\n{{ b }}".into()));
        let record = assemble(&r).record;
        assert_eq!(
            record.log_lines(),
            [
                "Launch: /opt/engine/llama-server (set in Settings)",
                "Arguments from ion: --model /m/x.gguf --host 127.0.0.1 --port 8080",
                "Arguments from Settings: --ctx-size 32768 --api-key",
                r#"Arguments from Extra arguments: [redacted] --alias "two words" --chat-template "a\nb""#,
                "Arguments from ion: --api-key-file /data/engine.key (engine key)",
                "Environment: set AMD_VULKAN_ICD=RADV",
                "Environment: removed LLAMA_SERVER_ROUTER_PORT",
                "Environment: inherited HF_TOKEN=[redacted]",
                "Environment: inherited LLAMA_ARG_CTX_SIZE=4096",
                r#"Environment: inherited LLAMA_ARG_CHAT_TEMPLATE="{{ a }}\n{{ b }}""#,
                "config.ini: /etc/llama.cpp/config.ini (not present)",
            ]
        );
        assert!(!serde_json::to_string(&record)
            .unwrap()
            .contains("sk-next-group"));
        assert_eq!(
            record.argv()[..3],
            ["/opt/engine/llama-server", "--model", "/m/x.gguf"]
        );
        // A secret option where a value belongs, doubled or after one that ends
        // Settings' list, is redacted and so is the word after it.
        for (first, second, value) in [
            ("--api-key", "--api-key", "sk-real"),
            ("--hf-token", "--hf-token", "hf_real"),
            ("-hft", "-hft", "hf_real"),
            ("--api_key", "-hft", "hf_real"),
        ] {
            let mut doubled = test_resolved();
            doubled.groups[2].words = [first, second, value].map(String::from).into();
            let mut dangling = test_resolved();
            dangling.groups[1].words.push(first.into());
            dangling.groups[2].words = [second, value].map(String::from).into();
            for (r, expected) in [
                (doubled, vec![first, "[redacted]", "[redacted]"]),
                (dangling, vec!["[redacted]", "[redacted]"]),
            ] {
                let record = assemble(&r).record;
                assert_eq!(record.args[2].words, expected, "{first} {second}");
                let json = serde_json::to_string(&record).unwrap();
                assert!(
                    !json.contains(value) && record.log_lines().iter().all(|l| !l.contains(value)),
                    "{json}"
                );
            }
        }
    }
    #[test]
    fn proposals_go_before_extra_arguments_and_never_replace_a_set_option() {
        let mut r = test_resolved();
        r.grammar = OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
            .map(Arc::new);
        let p = |option: &str, values: &[&str]| AppliedProposal {
            extension_id: "example.advisor".into(),
            surface_version: 2,
            option: option.into(),
            values: values.iter().map(|v| v.to_string()).collect(),
            reason: "example".into(),
        };
        let launch = assemble_with(&r, &[p("--parallel", &["2"])]).unwrap();
        let words = args(&launch.command);
        assert!(
            words.iter().position(|w| w == "--parallel")
                < words.iter().position(|w| w == "--alias")
        );
        assert_eq!(launch.record.args[2].provenance, Provenance::Extension);
        for (option, values, why) in [
            ("-c", vec!["4096"], "already set"),
            ("--ctx_size", vec!["4096"], "already set"),
            ("--alias", vec!["y"], "already set"),
            ("--port", vec!["1"], "managed by ion"),
            ("--api-key-file", vec!["k"], "managed by ion"),
            ("--not-an-option", vec![], "not an option"),
            ("--parallel", vec![], "wrong number of values"),
        ] {
            assert!(
                assemble_with(&r, &[p(option, &values)])
                    .unwrap_err()
                    .why
                    .contains(why),
                "{option}"
            );
        }
        r.inherited
            .push(("LLAMA_ARG_N_PARALLEL".into(), "4".into())); // the user's value through llama.cpp's env twin
        assert!(assemble_with(&r, &[p("--parallel", &["2"])])
            .unwrap_err()
            .why
            .contains("environment"));
        // llama.cpp reads LLAMA_ARG_NO_<X> as the option set to off.
        assert!(assemble_with(&r, &[p("--context-shift", &[])]).is_ok());
        r.inherited
            .push(("LLAMA_ARG_NO_CONTEXT_SHIFT".into(), "1".into()));
        assert_eq!(
            assemble_with(&r, &[p("--context-shift", &[])])
                .unwrap_err()
                .why,
            "already set by this launch's environment"
        );
        r.grammar = None;
        assert!(assemble_with(&r, &[p("--parallel", &["2"])])
            .unwrap_err()
            .why
            .contains("option list"));
    }

    /// `test_resolved` with an option list, its context group from `provenance`
    /// and no inherited context variable.
    fn context_from(provenance: Provenance) -> Resolved {
        let mut r = test_resolved();
        r.grammar = OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
            .map(Arc::new);
        r.groups[1] = ArgGroup {
            provenance,
            words: vec!["--ctx-size".into(), "8192".into()],
            shown: None,
            note: None,
        };
        r.inherited.retain(|(name, _)| name != "LLAMA_ARG_CTX_SIZE");
        r
    }

    fn proposal_at(version: u32, option: &str, values: &[&str]) -> AppliedProposal {
        AppliedProposal {
            extension_id: "example.advisor".into(),
            surface_version: version,
            option: option.into(),
            values: values.iter().map(|v| v.to_string()).collect(),
            reason: "example".into(),
        }
    }

    #[test]
    fn legacy_and_new_load_mode_proposals_respect_the_typed_launch_option() {
        let mut r = context_from(Provenance::Launch);
        r.grammar = OptionGrammar::from_help("--host HOST  bind host\n--port PORT  bind port\n--model FILE  model path\n--mmap, --no-mmap  memory mapping\n-lm, --load-mode MODE  model loading\n--mlock  lock memory").map(Arc::new);
        for typed in [
            vec!["--load-mode", "none"],
            vec!["--no-mmap"],
            vec!["--mlock"],
        ] {
            r.groups[1].words = typed.into_iter().map(String::from).collect();
            for (flag, values) in [
                ("--mmap", vec![]),
                ("--mlock", vec![]),
                ("-lm", vec!["none"]),
            ] {
                assert_eq!(
                    assemble_with(&r, &[proposal_at(3, flag, &values)])
                        .unwrap_err()
                        .why,
                    "already set by this launch"
                );
            }
        }
    }

    #[test]
    fn from_surface_version_3_a_proposal_replaces_only_ion_defaults() {
        let r = context_from(Provenance::IonDefault);
        // Version 2 keeps the earlier rule: a set option is refused.
        for version in [1, 2] {
            assert_eq!(
                assemble_with(&r, &[proposal_at(version, "--ctx-size", &["4096"])])
                    .unwrap_err()
                    .why,
                "already set by this launch"
            );
        }
        for (version, option) in [
            (3, "--ctx-size"),
            (3, "-c"),
            (3, "--ctx_size"),
            (4, "--ctx-size"),
        ] {
            let launch = assemble_with(
                &r,
                &[
                    proposal_at(version, option, &["4096"]),
                    proposal_at(version, "--parallel", &["2"]),
                ],
            )
            .unwrap();
            let words = args(&launch.command);
            assert_eq!(
                words[..10],
                [
                    "--model",
                    "/m/x.gguf",
                    "--host",
                    "127.0.0.1",
                    "--port",
                    "8080",
                    option,
                    "4096",
                    "--parallel",
                    "2"
                ],
                "{option}"
            );
            assert!(
                !words.iter().any(|w| w == "8192"),
                "the ion default is gone"
            );
            let sources: Vec<_> = launch.record.args.iter().map(|g| g.provenance).collect();
            assert_eq!(
                sources,
                [
                    Provenance::Ion,
                    Provenance::Extension,
                    Provenance::Extension,
                    Provenance::ExtraArgsLaunch,
                    Provenance::Ion
                ]
            );
            assert_eq!(
                launch.record.args[1].note.as_deref(),
                Some("example.advisor: example (replaces ion default --ctx-size 8192)")
            );
            assert_eq!(
                launch.record.args[2].note.as_deref(),
                Some("example.advisor: example")
            );
        }
        // The replacement still has to be a valid proposal.
        assert_eq!(
            assemble_with(&r, &[proposal_at(3, "--ctx-size", &[])])
                .unwrap_err()
                .why,
            "wrong number of values"
        );
        // A second proposal for the replaced option meets the first one.
        let twice = [
            proposal_at(3, "--ctx-size", &["4096"]),
            proposal_at(3, "-c", &["2048"]),
        ];
        assert_eq!(
            assemble_with(&r, &twice).unwrap_err().why,
            "already set by this launch"
        );
    }

    #[test]
    fn every_other_source_of_a_set_option_is_refused_at_every_version() {
        for provenance in [
            Provenance::Ion,
            Provenance::Launch,
            Provenance::Settings,
            Provenance::Recommended,
            Provenance::Extension,
            Provenance::ExtraArgsSettings,
            Provenance::ExtraArgsLaunch,
            Provenance::Environment,
            Provenance::ConfigIni,
            Provenance::EngineDefault,
        ] {
            let r = context_from(provenance);
            for version in [2, 3, 4] {
                assert_eq!(
                    assemble_with(&r, &[proposal_at(version, "--ctx-size", &["4096"])])
                        .unwrap_err()
                        .why,
                    "already set by this launch",
                    "{provenance:?} at version {version}"
                );
            }
        }
        // An ion default that another source also sets, or an inherited
        // variable would set, stays the user's value.
        let mut also_extra = context_from(Provenance::IonDefault);
        also_extra.groups[2]
            .words
            .extend(["-c".to_string(), "2048".into()]);
        let mut inherited = context_from(Provenance::IonDefault);
        inherited
            .inherited
            .push(("LLAMA_ARG_CTX_SIZE".into(), "2048".into()));
        let mut more_words = context_from(Provenance::IonDefault);
        more_words.groups[1]
            .words
            .extend(["--alias".to_string(), "y".into()]);
        // (Version 2 stops at the arguments that already set it.)
        for (r, why) in [
            (also_extra, "already set by this launch"),
            (inherited, "already set by this launch's environment"),
            (more_words, "already set by this launch"),
        ] {
            assert_eq!(
                assemble_with(&r, &[proposal_at(2, "--ctx-size", &["4096"])])
                    .unwrap_err()
                    .why,
                "already set by this launch"
            );
            assert_eq!(
                assemble_with(&r, &[proposal_at(3, "--ctx-size", &["4096"])])
                    .unwrap_err()
                    .why,
                why
            );
        }
        // An option nothing sets is proposed at every version, before the Extra arguments.
        for version in [2, 3, 4] {
            let launch = assemble_with(
                &context_from(Provenance::IonDefault),
                &[proposal_at(version, "--parallel", &["2"])],
            )
            .unwrap();
            assert_eq!(launch.record.args[1].provenance, Provenance::IonDefault);
            assert_eq!(launch.record.args[2].provenance, Provenance::Extension);
        }
    }

    #[test]
    fn a_record_derived_launch_assembles_proposals_as_ion_does() {
        use crate::launch_policy::{LaunchView, Purpose};
        let r = context_from(Provenance::IonDefault);
        let config = LaunchView::for_test().config;
        let mut view = LaunchView::new("llamacpp", Purpose::Check, config, assemble(&r).record);
        view.grammar = r.grammar.clone();
        let derived = resolved_from_view(&view);
        assert_eq!(assemble(&derived).record, assemble(&r).record);
        for proposals in [
            vec![proposal_at(3, "--ctx-size", &["4096"])],
            vec![proposal_at(2, "--parallel", &["2"])],
            Vec::new(),
        ] {
            assert_eq!(
                assemble_with(&derived, &proposals).unwrap().record,
                assemble_with(&r, &proposals).unwrap().record
            );
        }
        // With no Extra arguments, proposals still go before the engine key.
        let mut bare = context_from(Provenance::IonDefault);
        bare.groups.truncate(2);
        bare.extra_at = 2;
        view.record = assemble(&bare).record;
        let proposals = [proposal_at(2, "--parallel", &["2"])];
        assert_eq!(
            assemble_with(&resolved_from_view(&view), &proposals)
                .unwrap()
                .record,
            assemble_with(&bare, &proposals).unwrap().record
        );
    }

    #[test]
    fn assembling_proposals_keeps_the_resolved_launch_and_its_grammar_unchanged() {
        let mut resolved = test_resolved();
        resolved.grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .map(Arc::new);
        let groups = resolved.groups.clone();
        let before = assemble(&resolved);
        let proposal = AppliedProposal {
            extension_id: "example.advisor".into(),
            surface_version: 2,
            option: "--parallel".into(),
            values: vec!["2".into()],
            reason: "two conversations".into(),
        };
        let mut proposed = assemble_with(&resolved, &[proposal]).unwrap();
        assert!(Arc::ptr_eq(
            proposed.grammar.as_ref().unwrap(),
            resolved.grammar.as_ref().unwrap()
        ));
        assert_ne!(proposed.record, before.record);
        proposed.record.args[0].words.clear();
        proposed.command.arg("--alias").arg("another launch");
        let after = assemble(&resolved);
        assert_eq!(resolved.groups, groups);
        assert_eq!(after.record, before.record);
        assert_eq!(args(&after.command), args(&before.command));
    }
    #[test]
    fn url_credentials_are_redacted_in_the_record_but_not_in_the_command() {
        let mut r = test_resolved();
        r.groups[2].words.extend(
            [
                "--model-url",
                "https://user:pass@example.invalid/m.gguf",
                "--model-url=https://tok@example.invalid/x",
                "x=https://a:b@one.invalid,https://c:d@two.invalid",
            ]
            .map(String::from),
        );
        r.inherited.push((
            "HF_ENDPOINT".into(),
            "https://user:pass@mirror.example.invalid".into(),
        ));
        r.inherited.push((
            "HF_EXAMPLE".into(),
            "http://proxy.invalid,http://u:p@two.invalid".into(),
        ));
        let launch = assemble(&r);
        let json = serde_json::to_string(&launch.record).unwrap();
        let lines = launch.record.log_lines().join("\n");
        for text in [&json, &lines] {
            assert!(
                text.contains("https://[redacted]@example.invalid/m.gguf")
                    && text.contains("--model-url=https://[redacted]@example.invalid/x")
                    && text.contains("https://[redacted]@mirror.example.invalid"),
                "{text}"
            );
            assert!(!text.contains("pass") && !text.contains("tok"), "{text}");
            // Each URL of a list, in a word or a variable, loses its own.
            assert!(
                text.contains("x=https://[redacted]@one.invalid,https://[redacted]@two.invalid")
                    && text.contains("http://proxy.invalid,http://[redacted]@two.invalid"),
                "{text}"
            );
        }
        let words = args(&launch.command);
        assert!(
            words
                .iter()
                .any(|w| w == "https://user:pass@example.invalid/m.gguf")
                && words
                    .iter()
                    .any(|w| w == "--model-url=https://tok@example.invalid/x")
                && words
                    .iter()
                    .any(|w| w == "x=https://a:b@one.invalid,https://c:d@two.invalid")
        );
        // Only the user information goes: the path, an '@' after it and a
        // URL without credentials stay as written.
        for (word, shown) in [
            ("https://host.invalid/a@b", "https://host.invalid/a@b"),
            ("file:///m.gguf", "file:///m.gguf"),
            (
                "x=https://a:b@one.invalid/p,https://c@two.invalid?q",
                "x=https://[redacted]@one.invalid/p,https://[redacted]@two.invalid?q",
            ),
            (
                "https://u:p@ss@host.invalid#f",
                "https://[redacted]@host.invalid#f",
            ),
            ("s3://key@bucket", "s3://[redacted]@bucket"),
        ] {
            assert_eq!(redacted_word(word), shown, "{word}");
        }
    }
    #[test]
    fn unusual_url_credentials_and_embedded_secrets_stay_out_of_records() {
        for value in [
            "//user:secret@host.invalid/model",
            "https://user:sec/ret@host.invalid",
            "https://user:sec#ret@host.invalid",
            "https://user:sec?ret@host.invalid",
            "https://user:sec ret@host.invalid",
            "https://user:sec://ret@host.invalid",
            "https%3A%2F%2Fuser%3Asecret%40host.invalid",
            "https%253A%252F%252Fuser%253Asecret%2540host.invalid",
            "--x,--api-keysecret",
            "--x,--hf_tokensecret",
        ] {
            let mut r = test_resolved();
            r.groups[2].words = vec!["--alias".into(), value.into()];
            let launch = assemble(&r);
            let json = serde_json::to_string(&launch.record).unwrap();
            assert!(
                !json.contains("secret")
                    && !json.contains("sec/ret")
                    && !json.contains("sec#ret")
                    && !json.contains("sec?ret")
                    && !json.contains("sec ret")
                    && !json.contains("sec://ret"),
                "{json}"
            );
            assert!(launch.command.as_std().get_args().any(|arg| arg == value));
        }
        for value in [
            "//host.invalid/model",
            "https://host.invalid/a@b",
            "a%20b",
            "https://host.invalid/%E2%82%AC",
        ] {
            assert_eq!(without_url_credentials(value), value);
        }
    }

    #[test]
    fn proposal_notes_hide_url_credentials_in_json_and_log_lines() {
        let mut r = test_resolved();
        r.groups[1].note = Some("example: https://user:secret@host.invalid".into());
        r.program_source = Some("https://user:secret@host.invalid".into());
        let record = assemble(&r).record;
        assert!(!serde_json::to_string(&record).unwrap().contains("secret"));
        assert!(!record.log_lines().join("\n").contains("secret"));
        assert!(!note_line("https://user:secret@host.invalid").contains("secret"));
    }

    #[test]
    fn every_url_of_a_list_loses_its_user_information() {
        // An authority also ends where the next URL's scheme begins, and its
        // user information runs to its last '@', so a ',', ';' or '@' in the
        // user information stays hidden.
        let cases = [
            (
                "x=https://a:b@one.invalid,https://c:d@two.invalid",
                "x=https://[redacted]@one.invalid,https://[redacted]@two.invalid",
            ),
            (
                "http://proxy.invalid,http://u:p@two.invalid",
                "http://proxy.invalid,http://[redacted]@two.invalid",
            ),
            (
                "https://a:b@one.invalid;https://c:d@two.invalid",
                "https://[redacted]@one.invalid;https://[redacted]@two.invalid",
            ),
            (
                "https://u:p,q@host.invalid/x",
                "https://[redacted]@host.invalid/x",
            ),
            (
                "https://u:p@q@host.invalid",
                "https://[redacted]@host.invalid",
            ),
            ("--alias=a:b@c,d;e", "--alias=a:b@c,d;e"),
            ("https://host.invalid/a@b", "https://host.invalid/a@b"),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|&(word, shown)| {
                let got = redacted_word(word);
                (got != shown).then(|| format!("{word} gives {got}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
    #[test]
    fn a_value_glued_to_a_secret_option_is_redacted_in_the_record_but_not_in_the_command() {
        let glued = [
            "--api-keysk-x",
            "--api_keysk-x",
            "--hf-tokenhf_x",
            "--hf_tokenhf_x",
            "-hfthf_x",
            "--api-keysk=x",
        ];
        let mut r = test_resolved();
        r.groups[2].words = glued.map(String::from).into();
        let launch = assemble(&r);
        assert_eq!(
            launch.record.args[2].words,
            [
                "--api-key[redacted]",
                "--api_key[redacted]",
                "--hf-token[redacted]",
                "--hf_token[redacted]",
                "-hft[redacted]",
                "--api-key[redacted]"
            ]
        );
        let json = serde_json::to_string(&launch.record).unwrap();
        let lines = launch.record.log_lines().join("\n");
        for text in [&json, &lines] {
            assert!(
                ["sk-x", "hf_x", "sk=x"]
                    .iter()
                    .all(|value| !text.contains(value)),
                "{text}"
            );
        }
        assert_eq!(
            args(&launch.command)[8..14],
            glued,
            "the command keeps every word as written"
        );
        // A word that is an option of its own is left alone: a key option, or
        // one the binary's option list holds.
        r.groups[2].words = [
            "--api-key-file",
            "/k/a.key",
            "--api_key_file=/k/b.key",
            "--hf-token-file",
            "/k/token",
        ]
        .map(String::from)
        .into();
        assert_eq!(
            assemble(&r).record.args[2].words,
            [
                "--api-key-file",
                "/k/a.key",
                "--api_key_file=/k/b.key",
                "--hf-token[redacted]",
                "/k/token"
            ]
        );
        r.grammar = OptionGrammar::from_help("--host HOST    h\n--port PORT    p\n--model FNAME    m\n--hf-token-file FNAME    example\n").map(Arc::new);
        assert!(r.grammar.is_some());
        assert_eq!(
            assemble(&r).record.args[2].words,
            [
                "--api-key-file",
                "/k/a.key",
                "--api_key_file=/k/b.key",
                "--hf-token-file",
                "/k/token"
            ]
        );
    }
    #[test]
    fn log_lines_escape_line_separators_and_invisible_format_characters() {
        let mut r = test_resolved();
        // A backslash inside quotes is escaped too, so `a\" b` reads as one word.
        r.groups[2].words = [
            "--alias",
            "a\u{2028}[ion] forged",
            "--alias",
            "b\u{202e}c",
            "--alias",
            "d\u{ad}e\u{e0041}",
            "--alias",
            "a\\\" b",
        ]
        .map(String::from)
        .into();
        r.inherited
            .push(("LLAMA_ARG_ALIAS".into(), "x\u{2029}y".into()));
        let lines = assemble(&r).record.log_lines();
        for line in [
            r#"Arguments from Extra arguments: --alias "a\u{2028}[ion] forged" --alias "b\u{202e}c" --alias "d\u{ad}e\u{e0041}" --alias "a\\\" b""#,
            r#"Environment: inherited LLAMA_ARG_ALIAS="x\u{2029}y""#,
        ] {
            assert!(lines.iter().any(|l| l == line), "{line}: {lines:#?}");
        }
        // No character Rust's `{:?}` would escape, quotes and backslashes aside.
        let raw = |c: char| !matches!(c, '"' | '\'' | '\\') && c.escape_debug().nth(1).is_some();
        assert!(
            lines.iter().all(|line| !line.chars().any(raw)),
            "{lines:#?}"
        );
    }
    #[test]
    fn a_path_a_variable_name_or_a_note_stays_on_its_own_log_line() {
        // Each would otherwise start a forged [ion] line, then reverse the rest.
        let forged = "\n[ion] forged\u{202e}";
        let mut r = test_resolved();
        r.program = PathBuf::from(format!("/opt/x{forged}/llama-server"));
        r.groups[1].note = Some(format!("example{forged}"));
        r.inherited
            .push((format!("LLAMA_ARG_X{forged}"), "1".into()));
        r.config_files
            .push((PathBuf::from(format!("/home/u{forged}/config.ini")), true));
        let lines = assemble(&r).record.log_lines();
        let note = note_line(&format!(
            "llama-server: /opt/x{forged}/llama-server (set in Settings)"
        ));
        let raw = |c: char| !matches!(c, '"' | '\'' | '\\') && c.escape_debug().nth(1).is_some();
        let mut wrong: Vec<String> = [
            r#"Launch: "/opt/x\n[ion] forged\u{202e}/llama-server" (set in Settings)"#,
            r#"Arguments from Settings: --ctx-size 32768 (example\n[ion] forged\u{202e})"#,
            r#"Environment: inherited "LLAMA_ARG_X\n[ion] forged\u{202e}"=1"#,
            r#"config.ini: "/home/u\n[ion] forged\u{202e}/config.ini" (present)"#,
        ]
        .into_iter()
        .filter(|line| !lines.iter().any(|l| l == line))
        .map(|line| format!("missing {line}"))
        .collect();
        wrong.extend(
            lines
                .iter()
                .filter(|l| l.chars().any(raw))
                .map(|l| format!("raw {l:?}")),
        );
        if note
            != r#"[ion] llama-server: /opt/x\n[ion] forged\u{202e}/llama-server (set in Settings)"#
        {
            wrong.push(format!("note {note:?}"));
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
    #[test]
    fn secret_variables_are_redacted_by_any_secret_word_in_any_case() {
        let mut r = test_resolved();
        r.inherited.extend(
            [
                ("LLAMA_API_KEY", "value-one"),
                ("EXAMPLE_SECRET", "value-two"),
                ("EXAMPLE_PASSWORD", "value-three"),
                ("example_token", "value-four"),
            ]
            .map(|(name, value)| (name.to_string(), value.to_string())),
        );
        r.env.push(EnvChange::Set(
            "EXAMPLE_KEY_FILE".into(),
            "value-five".into(),
        ));
        let record = assemble(&r).record;
        let json = serde_json::to_string(&record).unwrap();
        let lines = record.log_lines().join("\n");
        for value in [
            "value-one",
            "value-two",
            "value-three",
            "value-four",
            "value-five",
        ] {
            assert!(
                !json.contains(value) && !lines.contains(value),
                "{value}: {json}"
            );
        }
        assert!(
            lines.contains("inherited example_token=[redacted]")
                && lines.contains("set EXAMPLE_KEY_FILE=[redacted]"),
            "{lines}"
        );
    }
    #[test]
    fn mlx_proposals_use_its_option_table() {
        let mut r = test_resolved();
        r.rule = ProposalRule::Mlx;
        r.groups[2].words = ["--temp", "0.7", "--top-p=0.9"].map(String::from).into();
        let p = |option: &str, values: &[&str]| AppliedProposal {
            extension_id: "example.advisor".into(),
            surface_version: 2,
            option: option.into(),
            values: values.iter().map(|v| v.to_string()).collect(),
            reason: "example".into(),
        };
        let launch = assemble_with(&r, &[p("--max-tokens", &["256"])]).unwrap();
        let words = args(&launch.command);
        assert!(
            words.iter().position(|w| w == "--max-tokens")
                < words.iter().position(|w| w == "--temp")
        );
        assert_eq!(launch.record.args[2].provenance, Provenance::Extension);
        // MLX's option table leaves out the options ion manages, so those
        // are not options of this engine.
        for (option, values, why) in [
            ("--temp", vec!["0.5"], "already set by this launch"),
            ("--top-p", vec!["0.5"], "already set by this launch"),
            ("--port", vec!["1"], "managed by ion"),
            ("--model", vec!["m"], "managed by ion"),
            ("--not-an-option", vec![], "not an option of this engine"),
            ("--trust-remote-code", vec!["1"], "wrong number of values"),
            ("--max-tokens", vec![], "wrong number of values"),
        ] {
            assert_eq!(
                assemble_with(&r, &[p(option, &values)]).unwrap_err().why,
                why,
                "{option}"
            );
        }
    }
    #[test]
    fn no_proposal_changes_which_web_pages_may_read_the_answers() {
        use crate::engine::origins;
        for (rule, option, word) in [
            (ProposalRule::Grammar, &origins::LLAMA, "--cors-origins"),
            (ProposalRule::Grammar, &origins::LLAMA, "--cors_origins"),
            (ProposalRule::Mlx, &origins::MLX, "--allowed-origins"),
        ] {
            // With ion's limit or the pages Settings names in the launch, and
            // where the engine had none.
            for (takes, named) in [
                (Some(true), None),
                (Some(true), Some("http://localhost:3000")),
                (None, None),
            ] {
                for surface_version in 2..=4 {
                    let mut r = test_resolved();
                    r.rule = rule;
                    r.grammar = OptionGrammar::from_help(include_str!(
                        "fixtures/llama-server-help-master.txt"
                    ))
                    .map(Arc::new);
                    origins::limit(&mut r.groups, option, takes, 8080, named, || None);
                    let proposal = AppliedProposal {
                        extension_id: "example.advisor".into(),
                        surface_version,
                        option: word.into(),
                        values: vec!["*".into()],
                        reason: "example".into(),
                    };
                    assert_eq!(
                        assemble_with(&r, &[proposal]).unwrap_err().why,
                        "managed by ion",
                        "{word} at {surface_version}"
                    );
                }
            }
        }
    }
    #[test]
    fn a_proposal_for_usage_figures_meets_the_rules_of_any_other_option() {
        let propose = |groups: &[(Provenance, &str)], surface_version| {
            let mut r = test_resolved();
            r.grammar =
                OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                    .map(Arc::new);
            r.groups
                .extend(groups.iter().map(|(provenance, word)| ArgGroup {
                    provenance: *provenance,
                    words: vec![word.to_string()],
                    shown: None,
                    note: None,
                }));
            let proposal = AppliedProposal {
                extension_id: "example.advisor".into(),
                surface_version,
                option: "--metrics".into(),
                values: Vec::new(),
                reason: "example".into(),
            };
            assemble_with(&r, &[proposal]).map(|launch| {
                let added = launch
                    .record
                    .args
                    .iter()
                    .find(|group| group.words == ["--metrics"]);
                added.unwrap().provenance
            })
        };
        for surface_version in 2..=4 {
            // Off in Settings, it joins as any option the launch leaves unset,
            // and the record names the extension.
            assert_eq!(
                propose(&[], surface_version).unwrap(),
                Provenance::Extension
            );
            // On, it is the user's: no surface version replaces it.
            let refused = propose(&[(Provenance::Settings, "--metrics")], surface_version);
            assert_eq!(refused.unwrap_err().why, "already set by this launch");
        }
    }
    #[test]
    fn ion_manages_the_engine_key_options() {
        let mut r = test_resolved();
        r.grammar = OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
            .map(Arc::new);
        r.groups[2].words = ["--alias", "x"].map(String::from).into();
        let p = |option: &str| AppliedProposal {
            extension_id: "example.advisor".into(),
            surface_version: 2,
            option: option.into(),
            values: vec!["k".into()],
            reason: "example".into(),
        };
        for option in ["--api-key", "--api_key", "--api-key-file"] {
            assert_eq!(
                assemble_with(&r, &[p(option)]).unwrap_err().why,
                "managed by ion",
                "{option}"
            );
        }
    }
}
