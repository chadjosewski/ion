//! The effective-launch record: what Herd started, each argument with the
//! source it came from, the environment and the config.ini files llama.cpp
//! reads. Secret values are already `[redacted]` in it.

use serde::{Deserialize, Serialize};

use super::Provenance;

/// A display snapshot of an effective launch. Herd redacts secrets while
/// assembling it; callers constructing records must redact their own values.
/// This record is not an executable command or a credential store.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct LaunchRecord {
    /// Verified membership of configured values in a stored preset, before
    /// Extra arguments or other sources determine effective precedence.
    /// Informational only; provider views and stop fingerprints omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<RecordedPreset>,
    /// Engine identifier, such as `llamacpp` or `mlx`.
    pub engine: String,
    /// Resolved executable path for display.
    pub program: String,
    /// Where Herd found the executable, when known.
    pub program_source: Option<String>,
    /// Argument groups in launch order.
    pub args: Vec<RecordedArgs>,
    /// Set, removed and inherited variables after redaction.
    pub env: Vec<RecordedEnv>,
    /// Engine configuration files and their observed presence.
    pub config_files: Vec<ConfigFile>,
}

/// An ordered argument group and its source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RecordedArgs {
    /// Where this argument group came from.
    pub provenance: Provenance,
    /// Redacted argument words, preserving word boundaries.
    pub words: Vec<String>,
    /// Optional explanation of the group.
    pub note: Option<String>,
}

impl RecordedArgs {
    /// An argument group with no explanatory note.
    pub fn new(provenance: Provenance, words: Vec<String>) -> Self {
        RecordedArgs {
            provenance,
            words,
            note: None,
        }
    }
}

/// How Herd treated an environment variable for this launch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EnvAction {
    /// Herd explicitly set the variable.
    Set,
    /// Herd removed the variable from the engine environment.
    Removed,
    /// The engine inherited the value from Herd's environment.
    Inherited,
}

/// One recorded environment change or inherited value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RecordedEnv {
    /// Environment variable name.
    pub name: String,
    /// Whether the variable was set, removed or inherited.
    pub action: EnvAction,
    /// Redacted value; absent for a removed variable.
    pub value: Option<String>,
}

impl RecordedEnv {
    /// A variable entry; the supplied value must already be redacted.
    pub fn new(name: impl Into<String>, action: EnvAction, value: Option<String>) -> Self {
        RecordedEnv {
            name: name.into(),
            action,
            value,
        }
    }
}

/// A configuration file the engine may read; presence does not prove validity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigFile {
    /// Configuration file path.
    pub path: String,
    /// Whether the path existed when the launch was resolved.
    pub present: bool,
}

impl ConfigFile {
    /// A file path with its observed presence.
    pub fn new(path: impl Into<String>, present: bool) -> Self {
        ConfigFile {
            path: path.into(),
            present,
        }
    }
}

impl LaunchRecord {
    /// Describes each Herd-default group as the Settings group it is, as
    /// launch fingerprints and providers built for a surface version before
    /// Herd defaults were recorded see it. Returns whether any group changed.
    pub(crate) fn ion_defaults_as_settings(&mut self) -> bool {
        let mut changed = false;
        for group in &mut self.args {
            if group.provenance == Provenance::IonDefault {
                group.provenance = Provenance::Settings;
                changed = true;
            }
        }
        changed
    }

    /// The command line as recorded: the program, then every argument in
    /// launch order.
    pub fn argv(&self) -> Vec<String> {
        std::iter::once(self.program.clone())
            .chain(
                self.args
                    .iter()
                    .flat_map(|group| group.words.iter().cloned()),
            )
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
        if let Some(preset) = &self.preset {
            lines.push(format!(
                "Configured values matching preset {}: {}",
                shown_inline(&preset.name),
                shown_inline(&preset.fields.join(", "))
            ));
        }
        for group in &self.args {
            let words: Vec<String> = group.words.iter().map(|word| shown_word(word)).collect();
            let mut line = format!(
                "Arguments from {}: {}",
                group.provenance.label(),
                words.join(" ")
            );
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
            let state = if file.present {
                "present"
            } else {
                "not present"
            };
            lines.push(format!("config.ini: {} ({state})", shown_word(&file.path)));
        }
        lines
    }
}

/// A word or value as a log line shows it: quoted when it is empty or holds
/// whitespace or a character that is not `decision::showable`, which is
/// escaped, so word boundaries stay visible, the entry stays on one line and
/// nothing in it reorders or hides what the line shows. Quotes and ambiguous
/// backslashes are escaped; ordinary path separators remain readable.
fn shown_word(word: &str) -> String {
    use super::decision::showable;
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c != '"' && !c.is_whitespace() && showable(c))
    {
        return word.to_string();
    }
    let mut quoted = String::from("\"");
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' if matches!(
                chars.peek(),
                None | Some('"' | '\\' | 'n' | 'r' | 't' | '0' | 'u')
            ) =>
            {
                quoted.push_str("\\\\")
            }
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
    let serialized = serde_json::to_vec(value);
    debug_assert!(serialized.is_ok(), "launch fingerprint must serialize");
    let bytes = serialized.unwrap_or_default();
    let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::shown_word;
    use crate::launch_policy::decision::shown_inline;

    #[test]
    fn log_words_preserve_readable_paths_and_unambiguous_boundaries() {
        for (word, shown) in [
            (
                r"C:\Program Files\Ion\ion-llm.exe",
                r#""C:\Program Files\Ion\ion-llm.exe""#,
            ),
            (r"C:\Program Files\", r#""C:\Program Files\\""#),
            (r#"a"b"#, r#""a\"b""#),
            ("a\nb", r#""a\nb""#),
            (r"a \n", r#""a \\n""#),
            (r"a \\b", r#""a \\\b""#),
        ] {
            assert_eq!(shown_word(word), shown, "{word:?}");
        }
    }

    #[test]
    fn inline_notes_distinguish_literal_escapes_from_control_characters() {
        assert_eq!(shown_inline("a\nb"), r"a\nb");
        assert_eq!(shown_inline(r"a\nb"), r"a\\nb");
        assert_ne!(shown_inline("a\nb"), shown_inline(r"a\nb"));
    }
}

/// A read-only snapshot of stored preset membership at resolution time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedPreset {
    pub id: String,
    pub name: String,
    pub fields: Vec<String>,
}
