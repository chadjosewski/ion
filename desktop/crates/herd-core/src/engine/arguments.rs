//! Shared, shell-free extra argument tokenization and reserved-option checks.
use crate::{HerdError, HerdResult};

const MANAGED_FLAGS: [&str; 4] = ["--host", "--port", "-m", "--model"];

/// The words of an extra-arguments string (see `extra_args_words`), or an
/// error naming `source`, the place the string was set.
pub(crate) fn parse_extra_args(value: &str, source: &str) -> HerdResult<Vec<String>> {
    extra_args_words(value)
        .map_err(|why| HerdError::validation(format!("Extra arguments in {source} {why}")))
}

/// Split an extra-arguments string into words (`split_words`). Refused,
/// with the reason phrased to follow "Extra arguments in …": unbalanced
/// quotes; JSON outside single quotes, whose double quotes the split would
/// remove (bare `{"a":1}` worked before quotes were honoured), named without
/// its text, which may hold a key, a URL's user information or a character
/// a message cannot show; and the flags Herd manages, also as `--flag=value`.
pub(crate) fn extra_args_words(value: &str) -> Result<Vec<String>, String> {
    let words = split_words(value).ok_or_else(|| {
        if cfg!(unix) {
            "have an unclosed quote or a trailing backslash. Close the quote or correct the escape."
                .to_string()
        } else {
            "have an unclosed quote. Close it before retrying.".to_string()
        }
    })?;
    if bare_json(value).is_some() {
        return Err(
            "have JSON outside single quotes, so its double quotes would be removed. \
             Wrap it in single quotes, e.g. '{\"enable_thinking\":false}'."
                .into(),
        );
    }
    if let Some(flag) = words.iter().find_map(|w| managed_flag(w)) {
        return Err(format!(
            "set {flag}, which Herd manages. Choose the model, host and port in the server \
             config instead."
        ));
    }
    Ok(words)
}

/// When `value` splits into other words than at whitespace alone, as Herd
/// split extra arguments before quotes counted: the words Start passes now,
/// then the old ones. A value saved back then may mean something else now.
#[cfg_attr(target_os = "macos", allow(dead_code))] // MLX arguments are never resplit.
pub(crate) fn resplit(value: &str) -> Option<(Vec<String>, Vec<String>)> {
    let now = split_words(value)?;
    let before: Vec<String> = value.split_whitespace().map(String::from).collect();
    (now != before).then_some((now, before))
}

/// The words Start passes for an extra-arguments string: POSIX quoting on
/// unix (`split_posix`), Windows-style quotes only elsewhere
/// (`split_windows`). None for an unclosed quote or, on unix, a trailing
/// backslash.
pub(crate) fn split_words(value: &str) -> Option<Vec<String>> {
    if cfg!(unix) {
        split_posix(value)
    } else {
        split_windows(value)
    }
}

/// Words as a POSIX shell splits them, without expanding anything:
/// whitespace separates words; single quotes keep what they hold as typed;
/// double quotes too, except that a backslash there escapes $ ` " \ and a
/// line break; outside quotes a backslash escapes any character. `#` is an
/// ordinary character, never a comment (shells and shlex drop the rest of
/// the line after one). None for an unclosed quote or a trailing backslash.
pub(crate) fn split_posix(value: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                '\n' => {}
                escaped => word.get_or_insert_with(String::new).push(escaped),
            },
            '\'' => {
                let word = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('$' | '`' | '"' | '\\') => word.push(c),
                            '\n' => {}
                            c => {
                                word.push('\\');
                                word.push(c);
                            }
                        },
                        c => word.push(c),
                    }
                }
            }
            c if c.is_whitespace() => words.extend(word.take()),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    Some(words)
}

/// Words split at whitespace, with single or double quotes grouping them
/// and removed; every other character is kept as typed, the backslash
/// included, so C:\models\x.gguf survives (POSIX rules would turn it into
/// C:modelsx.gguf). None for an unclosed quote.
pub(crate) fn split_windows(value: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    for c in value.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_with(String::new).push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_with(String::new);
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_with(String::new).push(c),
        }
    }
    if quote.is_some() {
        return None;
    }
    words.extend(word);
    Some(words)
}

/// The start of JSON that `split_words` would mangle: a `{` or `[` outside
/// quotes followed by a `"` that opens a quoted part, as in bare
/// `{"enable_thinking":false}`, which would reach llama-server as
/// `{enable_thinking:false}`.
pub(crate) fn bare_json(value: &str) -> Option<&str> {
    let mut chars = value.char_indices().peekable();
    let (mut single, mut double) = (false, false);
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '\\' if cfg!(unix) && !single => {
                chars.next();
            }
            '{' | '[' if !single && !double && chars.peek().is_some_and(|&(_, n)| n == '"') => {
                let rest = &value[i..];
                return Some(&rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())]);
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn managed_flag(word: &str) -> Option<&'static str> {
    MANAGED_FLAGS.into_iter().find(|flag| {
        word.strip_prefix(flag)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    })
}
