//! The effective-launch record: what Herd started, each argument with the
//! source it came from, the environment and the config.ini files llama.cpp
//! reads. Secret values are already `[redacted]` in it.

use serde::{Deserialize, Serialize};

use super::Provenance;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct LaunchRecord {
    pub engine: String,
    pub program: String,
    pub program_source: Option<String>,
    pub args: Vec<RecordedArgs>,
    pub env: Vec<RecordedEnv>,
    pub config_files: Vec<ConfigFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RecordedArgs {
    pub provenance: Provenance,
    pub words: Vec<String>,
    pub note: Option<String>,
}

impl RecordedArgs {
    pub fn new(provenance: Provenance, words: Vec<String>) -> Self {
        RecordedArgs { provenance, words, note: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EnvAction {
    Set,
    Removed,
    Inherited,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RecordedEnv {
    pub name: String,
    pub action: EnvAction,
    pub value: Option<String>,
}

impl RecordedEnv {
    pub fn new(name: impl Into<String>, action: EnvAction, value: Option<String>) -> Self {
        RecordedEnv { name: name.into(), action, value }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigFile {
    pub path: String,
    pub present: bool,
}

impl ConfigFile {
    pub fn new(path: impl Into<String>, present: bool) -> Self {
        ConfigFile { path: path.into(), present }
    }
}

impl LaunchRecord {
    /// The command line as recorded: the program, then every argument in
    /// launch order.
    pub fn argv(&self) -> Vec<String> {
        std::iter::once(self.program.clone())
            .chain(self.args.iter().flat_map(|group| group.words.iter().cloned()))
            .collect()
    }

    /// The record as lines for a log, one entry per line: the program path,
    /// each word, each variable's name and value and each config.ini path
    /// as `shown_word` shows it, and the program's source and each note as
    /// `decision::shown_inline` does.
    pub fn log_lines(&self) -> Vec<String> {
        use super::decision::shown_inline;
        let program = shown_word(&self.program);
        let mut lines = vec![match &self.program_source {
            Some(source) => format!("Launch: {program} ({})", shown_inline(source)),
            None => format!("Launch: {program}"),
        }];
        for group in &self.args {
            let words: Vec<String> = group.words.iter().map(|word| shown_word(word)).collect();
            let mut line = format!("Arguments from {}: {}", group.provenance.label(), words.join(" "));
            if let Some(note) = &group.note {
                line.push_str(&format!(" ({})", shown_inline(note)));
            }
            lines.push(line);
        }
        for var in &self.env {
            let name = shown_word(&var.name);
            let value = var.value.as_deref().map(shown_word).unwrap_or_default();
            lines.push(match var.action {
                EnvAction::Set => format!("Environment: set {name}={value}"),
                EnvAction::Removed => format!("Environment: removed {name}"),
                EnvAction::Inherited => format!("Environment: inherited {name}={value}"),
            });
        }
        for file in &self.config_files {
            let state = if file.present { "present" } else { "not present" };
            lines.push(format!("config.ini: {} ({state})", shown_word(&file.path)));
        }
        lines
    }
}

/// A word or value as a log line shows it: quoted when it is empty or holds
/// whitespace or a character that is not `decision::showable`, which is
/// escaped, so word boundaries stay visible, the entry stays on one line and
/// nothing in it reorders or hides what the line shows. Inside the quotes a
/// `"` or `\` is escaped too, so the quoted word reads back as one word.
fn shown_word(word: &str) -> String {
    use super::decision::showable;
    if !word.is_empty() && word.chars().all(|c| !c.is_whitespace() && showable(c)) {
        return word.to_string();
    }
    let mut quoted = String::from("\"");
    for c in word.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            c if !showable(c) => quoted.extend(c.escape_default()),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// A short, stable digest of `value`'s JSON: FNV-1a 64-bit, as 16 lowercase
/// hex digits.
pub(crate) fn fingerprint(value: &impl Serialize) -> String {
    // Herd's records serialize without fail: every map key is a string.
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}
