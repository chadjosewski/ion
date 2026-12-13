//! A llama-server's option grammar, read from its `--help`: every option's
//! names, negated forms included, how many values follow it and the
//! environment variable llama.cpp also reads it from. Herd checks launch
//! arguments against it, e.g. for the engine key of a server that listens
//! beyond loopback.

// MLX reads no --help, so macOS builds no grammar; only the key check's
// lookup runs there.
#![cfg_attr(target_os = "macos", allow(dead_code))]

use std::collections::btree_map::{BTreeMap, Entry};

/// One option of a llama-server's `--help`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct OptionSpec {
    /// Every name the option goes by, negated forms included, in `--help`
    /// order ("-kvu", "--kv-unified", "-no-kvu", "--no-kv-unified").
    pub names: Vec<String>,
    /// How many words after the option are its values: 0, 1 or 2.
    pub arity: u8,
    /// The environment variable llama.cpp also reads the option from
    /// ("LLAMA_ARG_CTX_SIZE" for `--ctx-size`), when it has one.
    pub env: Option<String>,
}

/// The options a llama-server binary lists in its `--help`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OptionGrammar {
    specs: Vec<OptionSpec>,
    /// Where each name's option is in `specs`.
    index: BTreeMap<String, usize>,
}

impl OptionGrammar {
    /// The options `help` defines, or None unless it defines `--host`,
    /// `--port` and `--model`, as every llama-server's `--help` does.
    ///
    /// A definition line has at most 4 leading spaces, then the option's
    /// names joined by ", ". When one space and a non-space follow them, a
    /// value hint runs from there to the next two spaces or the line end. Its
    /// words, split at spaces outside `[]{}()<>`, give the arity, at most 2;
    /// without a hint it is 0. The variable is NAME from the first
    /// `(env: NAME)` on the definition line or on the more deeply indented
    /// lines below it. The first definition of a name counts.
    pub fn from_help(help: &str) -> Option<OptionGrammar> {
        let lines: Vec<&str> = help.lines().collect();
        let mut grammar = OptionGrammar::default();
        for (at, line) in lines.iter().enumerate() {
            let Some((names, rest)) = definition(line) else {
                continue;
            };
            let place = grammar.specs.len();
            let mut kept = Vec::new();
            for name in names {
                if let Entry::Vacant(slot) = grammar.index.entry(name.to_string()) {
                    slot.insert(place);
                    kept.push(name.to_string());
                }
            }
            if kept.is_empty() {
                continue;
            }
            let hint = rest
                .strip_prefix(' ')
                .filter(|hint| hint.starts_with(|c: char| c != ' '))
                .map(|hint| hint.find("  ").map_or(hint, |end| &hint[..end]));
            let own = indent(line);
            let env = std::iter::once(*line)
                .chain(
                    lines[at + 1..]
                        .iter()
                        .copied()
                        .take_while(|next| indent(next) > own),
                )
                .find_map(env_name);
            grammar.specs.push(OptionSpec {
                names: kept,
                arity: hint.map_or(0, |hint| hint_words(hint).min(2) as u8),
                env,
            });
        }
        ["--host", "--port", "--model"]
            .into_iter()
            .all(|name| grammar.lookup(name).is_some())
            .then_some(grammar)
    }

    /// The option `word` names. In a word that starts with `--`, `_` counts
    /// as `-`, as llama.cpp reads it (`--ctx_size` is `--ctx-size`); a word
    /// that holds `=` names none, since llama.cpp takes no `--option=value`.
    pub fn lookup(&self, word: &str) -> Option<&OptionSpec> {
        if word.contains('=') {
            return None;
        }
        let place = if word.starts_with("--") {
            self.index.get(word.replace('_', "-").as_str())
        } else {
            self.index.get(word)
        }?;
        self.specs.get(*place)
    }

    /// Every option, in `--help` order.
    pub fn specs(&self) -> &[OptionSpec] {
        &self.specs
    }
}

/// A definition line of llama.cpp `--help`: at most 4 leading spaces, then
/// option names joined by ", " ("-fa,   --flash-attn [on|off|auto]   set
/// Flash ..."). Its names, and the text after the last one.
pub(crate) fn definition(line: &str) -> Option<(Vec<&str>, &str)> {
    if indent(line) > 4 {
        return None;
    }
    let mut rest = line.trim_start_matches(' ');
    let mut names = Vec::new();
    while let Some(name) = flag_name(rest) {
        names.push(name);
        rest = &rest[name.len()..];
        match rest.strip_prefix(',') {
            Some(more) => rest = more.trim_start_matches(' '),
            None => break,
        }
    }
    (!names.is_empty()).then_some((names, rest))
}

/// A flag at the start of `s`: dashes, then a letter or digit, then letters,
/// digits, dashes and dots (`--fim-qwen-1.5b-default`).
fn flag_name(s: &str) -> Option<&str> {
    let end = s
        .find(|c: char| !(c == '-' || c == '.' || c.is_ascii_alphanumeric()))
        .unwrap_or(s.len());
    let name = &s[..end];
    let body = name.trim_start_matches('-');
    (name.starts_with('-') && body.starts_with(|c: char| c.is_ascii_alphanumeric())).then_some(name)
}

/// How many spaces `line` starts with.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The words of a value hint. Spaces split it, except inside `[]{}()<>`:
/// "<tensor name pattern>=<buffer type>,..." is one word, "START END" two.
fn hint_words(hint: &str) -> usize {
    let mut depth = 0usize;
    let mut words = 0;
    let mut in_word = false;
    for c in hint.chars() {
        match c {
            '[' | '{' | '(' | '<' => depth += 1,
            ']' | '}' | ')' | '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c == ' ' && depth == 0 {
            in_word = false;
        } else if !in_word {
            words += 1;
            in_word = true;
        }
    }
    words
}

/// NAME from the first `(env: NAME)` in `line`.
fn env_name(line: &str) -> Option<String> {
    line.match_indices("(env: ").find_map(|(at, open)| {
        let name = &line[at + open.len()..];
        let end = name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
        (end > 0 && name[end..].starts_with(')')).then(|| name[..end].to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn master_help_gives_every_option_its_arity() {
        let g = OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
            .expect("a llama-server help text");
        for (word, arity) in [
            ("-c", 1),
            ("--ctx-size", 1),
            ("--ctx_size", 1),
            ("--load-mode", 1),
            ("-fa", 1),
            ("--log-prefix", 0),
            ("--no-log-prefix", 0),
            ("-no-kvu", 0),
            ("--control-vector-layer-range", 2),
            ("-ot", 1),
            ("--temp", 1),
            ("--cache-ram", 1),
            ("--api-key", 1),
            ("--api-key-file", 1),
        ] {
            assert_eq!(g.lookup(word).map(|s| s.arity), Some(arity), "{word}");
        }
        for unknown in ["--mmap", "--no-mmap", "--api-key=x", "-c_x", "value"] {
            assert!(g.lookup(unknown).is_none(), "{unknown}");
        }
        assert!(g
            .lookup("--kv_unified")
            .is_some_and(|s| s.names.iter().any(|n| n == "--kv-unified")));
        assert_eq!(
            g.lookup("--parallel").and_then(|s| s.env.as_deref()),
            Some("LLAMA_ARG_N_PARALLEL")
        );
        assert_eq!(
            g.lookup("-c").and_then(|s| s.env.as_deref()),
            Some("LLAMA_ARG_CTX_SIZE")
        );
        // A dot inside a name is part of it.
        assert_eq!(
            g.lookup("--fim-qwen-1.5b-default").map(|s| s.arity),
            Some(0)
        );
        assert!(g.lookup("--fim-qwen-1").is_none());
    }
    #[test]
    fn old_builds_and_other_text() {
        let b6153 = "-m,    --model FNAME                    model path\n--host HOST                             ip\n--port PORT                             port\n-fa,   --flash-attn                     enable Flash Attention (default: disabled)\n";
        assert_eq!(
            OptionGrammar::from_help(b6153)
                .unwrap()
                .lookup("--flash-attn")
                .unwrap()
                .arity,
            0
        );
        assert!(
            OptionGrammar::from_help("llama-server: error while loading shared libraries")
                .is_none()
        );
    }
}
