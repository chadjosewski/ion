//! The decision envelope that launch policy extensions return.

use serde::{Deserialize, Serialize};

use crate::engine::launch::{redacted_word, ProposalError};

const MAX_HEADLINE: usize = 300;
const MAX_FINDINGS: usize = 16;
const MAX_ACTIONS: usize = 3;
const MAX_PATCHES: usize = 8;
const MAX_TABLES: usize = 8;
const MAX_ROWS: usize = 32;
const MAX_SHORT: usize = 200;

/// Whether a launch is admitted, admitted with a runtime watch, or refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Outcome {
    #[default]
    /// Allow this launch without requiring a runtime watch.
    Admit,
    /// Allow this launch only with a registered runtime watch.
    AdmitWatched,
    /// Prevent this launch.
    Refuse,
}

/// The source of a launch value, as shown in findings and launch records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Provenance {
    /// A value managed by ion.
    Ion,
    /// A value supplied by this launch configuration.
    Launch,
    /// A shared Settings value.
    Settings,
    /// A shared Settings value that still holds the default ion ships.
    /// ion treats it as [`Provenance::Settings`] in every check, patch and
    /// launch fingerprint. Surface version 3 introduced it: a provider that
    /// declares an earlier version is given every launch record with it
    /// described as Settings, and only a launch advisor at version 3 or
    /// later may replace it (see [`LaunchAdvisor`](super::LaunchAdvisor)).
    IonDefault,
    /// A value added by the recommended-flags resolver.
    Recommended,
    /// A value proposed by a launch policy extension.
    Extension,
    /// An Extra arguments word from Settings.
    ExtraArgsSettings,
    /// An Extra arguments word from this launch.
    ExtraArgsLaunch,
    /// An inherited or explicitly set environment value.
    Environment,
    /// A value from an engine configuration file.
    ConfigIni,
    /// The engine's own default.
    EngineDefault,
}

impl Provenance {
    /// The user-facing name of this source.
    pub fn label(self) -> &'static str {
        match self {
            Provenance::Ion => "ion",
            Provenance::Launch => "this launch",
            Provenance::Settings => "Settings",
            Provenance::IonDefault => "ion default",
            Provenance::Recommended => "Recommended flags",
            Provenance::Extension => "launch policy extension",
            Provenance::ExtraArgsSettings => "Extra arguments in Settings",
            Provenance::ExtraArgsLaunch => "Extra arguments",
            Provenance::Environment => "environment",
            Provenance::ConfigIni => "config.ini",
            Provenance::EngineDefault => "engine default",
        }
    }
}

/// A field-specific explanation, with optional value, source and named limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Finding {
    /// Config field or extension field path to mark in the UI.
    pub field: String,
    /// Display value relevant to this finding, if supplied.
    pub value: Option<String>,
    /// Where the value came from, if known.
    pub provenance: Option<Provenance>,
    /// Name of the constraint that the value violates.
    pub limit: Option<String>,
    /// User-facing explanation of the finding.
    pub text: String,
}

impl Finding {
    /// A finding with no value, source or named limit.
    pub fn new(field: impl Into<String>, text: impl Into<String>) -> Self {
        Finding {
            field: field.into(),
            value: None,
            provenance: None,
            limit: None,
            text: text.into(),
        }
    }
    /// Attach the relevant display value.
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }
    /// Attach the source of the value.
    pub fn with_provenance(mut self, provenance: Provenance) -> Self {
        self.provenance = Some(provenance);
        self
    }
    /// Attach the name of the violated constraint.
    pub fn with_limit(mut self, name: impl Into<String>) -> Self {
        self.limit = Some(name.into());
        self
    }
}

/// A reserved, optional finding limit name a provider may set
/// ([`Finding::with_limit`]) so the desktop can tell states apart; it reads
/// states from these names, never from text. On a refusal: no measured
/// profile covers this model and shape.
pub const LIMIT_UNMEASURED: &str = "unmeasured";
/// A reserved, optional finding limit name a provider may set
/// ([`Finding::with_limit`]) so the desktop can tell states apart. On an
/// admission: the advisor chose a smaller context than it would with more
/// free memory.
pub const LIMIT_REDUCED_CONTEXT: &str = "reduced_context";
/// A reserved, optional finding limit name a provider may set
/// ([`Finding::with_limit`]) so the desktop can tell states apart. On a
/// transient refusal: a model file is still being verified, and the desktop
/// keeps the launch Checking, showing the headline, for as long as each
/// re-check returns it.
pub const LIMIT_CHECKING_FILES: &str = "checking_files";
/// A reserved finding limit name set only by ion's core, never by a
/// provider: a provider failed, was cancelled, returned a decision ion
/// cannot read, or asked for a watched start without a registered watch.
pub const LIMIT_PROVIDER_FAILURE: &str = "provider_failure";
/// A reserved finding limit name set only by ion's core, never by a
/// provider: a provider is registered incorrectly, or this computer's launch
/// policy cannot be met.
pub const LIMIT_SETUP: &str = "setup";

/// One replacement value applied by an action; field paths use `/` separators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Patch {
    /// Config field, `settings/<field>`, or `extensions/<id>/<key>`.
    pub field: String,
    /// Replacement JSON value; null clears an optional field.
    pub value: serde_json::Value,
}

/// A user-selected correction containing one or more field replacements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Action {
    /// Text for the correction button.
    pub label: String,
    /// Replacements applied together when the user chooses this action.
    pub patch: Vec<Patch>,
}

impl Action {
    /// An action with no replacements; add them with `set` before use.
    pub fn new(label: impl Into<String>) -> Self {
        Action {
            label: label.into(),
            patch: Vec::new(),
        }
    }
    /// Append a field replacement to this action.
    pub fn set(mut self, field: impl Into<String>, value: serde_json::Value) -> Self {
        self.patch.push(Patch {
            field: field.into(),
            value,
        });
        self
    }
}

/// One label/value pair explaining a decision calculation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WorkingRow {
    /// Name of the quantity or calculation.
    pub label: String,
    /// Formatted result shown beside the label.
    pub value: String,
}

/// A titled set of calculation rows shown with a decision or stop reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WorkingTable {
    /// Heading for the calculation.
    pub title: String,
    /// Rows in display order.
    pub rows: Vec<WorkingRow>,
}

impl WorkingTable {
    /// An empty calculation table.
    pub fn new(title: impl Into<String>) -> Self {
        WorkingTable {
            title: title.into(),
            rows: Vec::new(),
        }
    }
    /// Append a calculation row in display order.
    pub fn row(mut self, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.rows.push(WorkingRow {
            label: label.into(),
            value: value.into(),
        });
        self
    }
}

/// The result of checking a launch or save. Constructors do not validate it;
/// ion validates provider answers before using them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Decision {
    /// Required in JSON, so that an empty or unrelated object never reads as
    /// an admission; every other field has a default.
    pub outcome: Outcome,
    #[serde(default)]
    /// Whether a refused launch may succeed after waiting; only valid for refusals.
    pub transient: bool,
    #[serde(default)]
    /// Whether a refusal also prevents saving; cannot accompany `transient`.
    pub blocks_save: bool,
    #[serde(default)]
    /// Summary shown to the user; required for refused or watched outcomes.
    pub headline: String,
    #[serde(default)]
    /// Field-level explanations in display order.
    pub findings: Vec<Finding>,
    #[serde(default)]
    /// User-selected corrections; permitted only on refusals.
    pub actions: Vec<Action>,
    #[serde(default)]
    /// Supporting calculations in display order.
    pub working: Vec<WorkingTable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Registered provider id, assigned by ion before validation.
    pub source: Option<String>,
}

impl Decision {
    /// An admission with no findings, actions or watch requirement.
    pub fn admit() -> Self {
        Decision::default()
    }
    /// An admission requiring a registered runtime watch.
    pub fn admit_watched(headline: impl Into<String>) -> Self {
        Decision {
            outcome: Outcome::AdmitWatched,
            headline: headline.into(),
            ..Decision::default()
        }
    }
    /// A permanent refusal that does not block saving unless requested.
    pub fn refuse(headline: impl Into<String>) -> Self {
        Decision {
            outcome: Outcome::Refuse,
            headline: headline.into(),
            ..Decision::default()
        }
    }
    /// Mark this refusal as eligible for a later check.
    pub fn transient(mut self) -> Self {
        self.transient = true;
        self
    }
    /// Make this refusal block preset saves and autostart installation.
    pub fn blocking_save(mut self) -> Self {
        self.blocks_save = true;
        self
    }
    /// Append a field-level explanation.
    pub fn with_finding(mut self, finding: Finding) -> Self {
        self.findings.push(finding);
        self
    }
    /// Append a user-selected correction to this refusal.
    pub fn with_action(mut self, action: Action) -> Self {
        self.actions.push(action);
        self
    }
    /// Append a supporting calculation table.
    pub fn with_working(mut self, table: WorkingTable) -> Self {
        self.working.push(table);
        self
    }
    /// Whether the outcome refuses this launch.
    pub fn is_refusal(&self) -> bool {
        self.outcome == Outcome::Refuse
    }

    /// Returns the first broken rule, if any.
    pub fn validate(&self) -> Result<(), String> {
        let refusal = self.is_refusal();
        if self.outcome != Outcome::Admit && self.headline.is_empty() {
            return Err("the headline is empty".into());
        }
        check_text("headline", &self.headline, 0, MAX_HEADLINE)?;
        if !refusal && (self.transient || self.blocks_save) {
            return Err("only a refusal can be transient or block saving".into());
        }
        if self.transient && self.blocks_save {
            return Err("a decision cannot be both transient and block saving".into());
        }
        validate_findings(&self.findings)?;
        if !self.actions.is_empty() && !refusal {
            return Err("only a refusal can carry actions".into());
        }
        if self.actions.len() > MAX_ACTIONS {
            return Err(format!("more than {MAX_ACTIONS} actions"));
        }
        for action in &self.actions {
            validate_action(action)?;
        }
        validate_tables(&self.working)?;
        if let Some(source) = &self.source {
            check_text("source", source, 0, MAX_SHORT)?;
        }
        Ok(())
    }
}

/// Why a runtime watch requests a stop. ion validates the reason and sets
/// its source to the registered provider before exposing it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct StopReason {
    /// Nonempty summary of the stop.
    pub headline: String,
    /// Field-level explanations in display order.
    pub findings: Vec<Finding>,
    /// Supporting calculations in display order.
    pub working: Vec<WorkingTable>,
    /// Whether the watch requests immediate termination.
    pub immediate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// Registered provider id assigned by ion.
    pub source: Option<String>,
}

impl StopReason {
    /// A stop reason with no findings or calculations and no immediate-stop request.
    pub fn new(headline: impl Into<String>) -> Self {
        StopReason {
            headline: headline.into(),
            ..StopReason::default()
        }
    }
    /// Request immediate termination rather than a graceful stop.
    pub fn immediate(mut self) -> Self {
        self.immediate = true;
        self
    }
    /// Append a field-level explanation.
    pub fn with_finding(mut self, finding: Finding) -> Self {
        self.findings.push(finding);
        self
    }
    /// Append a supporting calculation table.
    pub fn with_working(mut self, table: WorkingTable) -> Self {
        self.working.push(table);
        self
    }
    /// Reject empty, oversized or unsafe display text and invalid findings/tables.
    pub fn validate(&self) -> Result<(), String> {
        check_text("headline", &self.headline, 1, MAX_HEADLINE)?;
        validate_findings(&self.findings)?;
        validate_tables(&self.working)?;
        if let Some(source) = &self.source {
            check_text("source", source, 0, MAX_SHORT)?;
        }
        Ok(())
    }
}

/// The decision that blocks the most: the highest severity wins and a tie keeps the first.
pub(crate) fn strictest(decisions: impl IntoIterator<Item = Decision>) -> Decision {
    fn severity(d: &Decision) -> u8 {
        match d.outcome {
            Outcome::Admit => 0,
            Outcome::AdmitWatched => 1,
            Outcome::Refuse if d.blocks_save => 4,
            Outcome::Refuse if d.transient => 2,
            Outcome::Refuse => 3,
        }
    }
    let mut best: Option<Decision> = None;
    for d in decisions {
        match &best {
            Some(b) if severity(b) >= severity(&d) => {}
            _ => best = Some(d),
        }
    }
    best.unwrap_or_default()
}

// ion's own decisions and stops about launch policy extensions. Their
// findings name the field `engine`, and a decision or stop about one
// provider has its id as `source`.

const ENGINE_FIELD: &str = "engine";

const PROPOSAL_HEADLINE: &str =
    "A launch policy extension proposed a setting ion cannot apply, so ion did not start the launch.";

/// The most characters of a proposed option that a refusal shows.
const SHOWN_OPTION: usize = 64;

/// `decision`, as one about the provider `id`.
fn about(mut decision: Decision, id: &str) -> Decision {
    decision.source = Some(id.to_string());
    decision
}

/// The provider `id` did not answer before ion stopped waiting.
pub(crate) fn provider_timed_out(id: &str) -> Decision {
    let headline = "A launch policy extension did not answer in time. Try again in a moment.";
    let text = format!("Extension \"{id}\" did not answer before this check's deadline.");
    about(
        Decision::refuse(headline)
            .transient()
            .with_finding(Finding::new(ENGINE_FIELD, text)),
        id,
    )
}

/// The shared deadline expired before ion could call provider `id`.
pub(crate) fn provider_not_called(id: &str) -> Decision {
    let headline = "Launch policy checking ran out of time before every extension could be called. Try again in a moment.";
    let text = format!(
        "Extension \"{id}\" was not called because the check's deadline had already passed."
    );
    about(
        Decision::refuse(headline)
            .transient()
            .with_finding(Finding::new(ENGINE_FIELD, text)),
        id,
    )
}

/// The runtime cancelled provider `id`'s queued task before its callback ran.
pub(crate) fn provider_cancelled(id: &str) -> Decision {
    let headline = "Launch policy checking was interrupted, so ion did not start the launch.";
    let text = format!("The task for extension \"{id}\" was cancelled before its check ran.");
    about(
        Decision::refuse(headline)
            .with_finding(Finding::new(ENGINE_FIELD, text).with_limit(LIMIT_PROVIDER_FAILURE)),
        id,
    )
}

/// The provider `id` panicked.
pub(crate) fn provider_failed(id: &str) -> Decision {
    let headline =
        "A launch policy extension failed while checking this launch, so ion did not start it.";
    let text = format!("Extension \"{id}\" stopped with an internal error.");
    about(
        Decision::refuse(headline)
            .with_finding(Finding::new(ENGINE_FIELD, text).with_limit(LIMIT_PROVIDER_FAILURE)),
        id,
    )
}

/// The provider `id` returned a decision that breaks the rule `why`.
pub(crate) fn provider_unreadable(id: &str, why: &str) -> Decision {
    let headline = "A launch policy extension returned a decision ion cannot read, so ion did not start the launch.";
    let text = format!("Extension \"{id}\": {why}.");
    about(
        Decision::refuse(headline)
            .with_finding(Finding::new(ENGINE_FIELD, text).with_limit(LIMIT_PROVIDER_FAILURE)),
        id,
    )
}

/// The provider `id` has not returned from an earlier call that ran out of
/// time.
pub(crate) fn provider_busy(id: &str) -> Decision {
    let headline =
        "A launch policy extension is still busy with an earlier check. Try again in a moment.";
    about(Decision::refuse(headline).transient(), id)
}

/// ion has no option list for this llama-server (its `--help` failed or
/// listed none), so it cannot check proposals against it. Transient: ion
/// reads `--help` again after a while.
pub(crate) fn option_list_unavailable() -> Decision {
    let headline = "ion could not read this llama-server's option list, so it cannot apply launch policy settings yet. Try again in a moment.";
    Decision::refuse(headline).transient()
}

/// A proposal ion cannot apply. The finding's value is the option, as
/// `shown_option` shows it.
pub(crate) fn proposal_rejected(error: &ProposalError) -> Decision {
    let text = format!("{} ({}).", error.why, error.extension_id);
    let finding = Finding::new(ENGINE_FIELD, text).with_value(shown_option(&error.option));
    about(
        Decision::refuse(PROPOSAL_HEADLINE).with_finding(finding),
        &error.extension_id,
    )
}

/// Proposals that give `option` different values.
pub(crate) fn proposals_conflict(option: &str) -> Decision {
    let text = "proposed by two extensions with different values.";
    let finding = Finding::new(ENGINE_FIELD, text).with_value(shown_option(option));
    Decision::refuse(PROPOSAL_HEADLINE).with_finding(finding)
}

/// A proposed option as a refusal shows it: only up to its first whitespace
/// character, with `…` added when anything was cut, because a provider may
/// have written an option and its value as one word; with a secret option's
/// `=` value and the user information of a URL redacted (`redacted_word`);
/// and then as `shown_text` writes it.
fn shown_option(option: &str) -> String {
    let (word, cut) = match option.find(char::is_whitespace) {
        Some(at) => (&option[..at], true),
        None => (option, false),
    };
    let shown = shown_text(&redacted_word(word));
    if cut && !shown.ends_with('…') {
        format!("{shown}…")
    } else {
        shown
    }
}

/// `text` as a finding or problem shows it: as given when it holds 1 to 64
/// characters, each `showable`; otherwise quoted and escaped, as `{:?}`
/// writes it, and cut after 64 characters with `…`, so it stays short and on
/// one line, and nothing in it reorders or hides what it shows.
pub(crate) fn shown_text(text: &str) -> String {
    let length = text.chars().count();
    if (1..=SHOWN_OPTION).contains(&length) && text.chars().all(showable) {
        return text.to_string();
    }
    let escaped = format!("{text:?}");
    match escaped.char_indices().nth(SHOWN_OPTION) {
        Some((cut, _)) => format!("{}…", &escaped[..cut]),
        None => escaped,
    }
}

/// `text` on one line as a person reads it: line breaks, control and format
/// characters become spaces, and backslashes stay single, so a Windows path
/// reads as written.
pub(crate) fn plain_inline(text: &str) -> String {
    text.chars()
        .map(|c| if showable(c) { c } else { ' ' })
        .collect()
}

/// `text` as a log line or message shows it within a sentence: in full and
/// unquoted, with each character that is not `showable` escaped as
/// `char::escape_default` writes it (`\n`, `\u{202e}`), so it stays on one
/// line and nothing in it reorders or hides what the line shows. Literal
/// backslashes are doubled to distinguish them from these escapes.
pub(crate) fn shown_inline(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\\' {
            shown.push_str("\\\\");
        } else if showable(c) {
            shown.push(c);
        } else {
            shown.extend(c.escape_default());
        }
    }
    shown
}

/// Whether a message, record or log line may show `c` as it is: false for
/// every character in Unicode's general categories Cc (control, which
/// `char::is_control` covers), Zl and Zp (U+2028 and U+2029, which end a
/// line) and Cf (format characters, which can reorder, join, hide or
/// annotate text, such as the bidirectional controls, the zero-width
/// characters, the soft hyphen and the tag characters). Rust's standard
/// library has no lookup by general category, so the Cf ranges are listed
/// here, as Unicode 16.0 assigns them.
pub(crate) fn showable(c: char) -> bool {
    !c.is_control()
        && !matches!(
            c,
            // Zl and Zp.
            '\u{2028}' | '\u{2029}'
            // Cf, Unicode's format characters.
            | '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
        )
}

/// Extension `id` requested a watched start without registering its own watch.
pub(crate) fn watched_without_watch(id: &str) -> Decision {
    let headline = "A launch policy extension asked for a watched start, but no watch from that extension is registered, so ion did not start the launch.";
    let text = format!("Extension \"{id}\" asked for a watched start without registering a watch.");
    about(
        Decision::refuse(headline)
            .with_finding(Finding::new(ENGINE_FIELD, text).with_limit(LIMIT_PROVIDER_FAILURE)),
        id,
    )
}

/// ion's stop because of the watch `id`, which it names as `source`.
fn stop_about(headline: &str, id: &str) -> StopReason {
    StopReason {
        source: Some(id.to_string()),
        ..StopReason::new(headline)
    }
}

/// The watch `id` panicked, or ended before its server did.
pub(crate) fn watch_stopped(id: &str) -> StopReason {
    stop_about(
        "A launch policy extension stopped watching this server, so ion stopped it.",
        id,
    )
}

/// The engine's `/health` answered 503, so it can no longer serve.
pub(crate) fn engine_cannot_serve() -> StopReason {
    StopReason {
        source: Some("ion".to_string()),
        ..StopReason::new("The engine reported that it can no longer serve requests (/health answered 503), so ion stopped it.")
    }
}

/// The watch `id` asked for a stop with a reason that fails validation.
pub(crate) fn stop_unreadable(id: &str) -> StopReason {
    stop_about(
        "A launch policy extension stopped this server with a reason ion cannot read.",
        id,
    )
}

/// A provider that failed registration (`Extensions::problems`).
pub(crate) fn registration_problem(problem: &str) -> Decision {
    let headline = "A launch policy extension is registered incorrectly, so ion starts no server.";
    Decision::refuse(headline)
        .with_finding(Finding::new(ENGINE_FIELD, problem).with_limit(LIMIT_SETUP))
}

/// This computer's launch policy requires the extension `id`, which this
/// build does not include.
pub(crate) fn missing_extension(id: &str) -> Decision {
    let headline = format!(
        "This computer's launch policy requires the extension \"{id}\", which this build of ion does not include."
    );
    let text = "Ask your administrator for a build of ion that includes it.";
    Decision::refuse(headline)
        .with_finding(Finding::new(ENGINE_FIELD, text).with_limit(LIMIT_SETUP))
}

/// This computer's launch policy file, at `path`, cannot be used, for the
/// reason `why`.
pub(crate) fn untrusted_policy(path: &str, why: &str) -> Decision {
    let headline = "This computer's launch policy file cannot be used, so ion starts no server.";
    let text = format!("{why}. Ask an administrator to fix or remove the file.");
    Decision::refuse(headline).with_finding(
        Finding::new(ENGINE_FIELD, text)
            .with_value(path)
            .with_limit(LIMIT_SETUP),
    )
}

/// ion's refusal of a launch for a problem with this computer's setup, or
/// with this launch's own address, port or key option: one finding on `field`, carrying `LIMIT_SETUP`.
/// Not transient, and it never blocks a save.
fn setup_refusal(headline: &str, field: &str, value: Option<&str>, text: &str) -> Decision {
    let mut finding = Finding::new(field, setup_text(text)).with_limit(LIMIT_SETUP);
    if let Some(value) = value {
        finding = finding.with_value(shown_text(value));
    }
    Decision::refuse(headline).with_finding(finding)
}

/// `text` as a finding shows it: each line break, control or format
/// character (each one `showable` rejects) becomes a space, backslashes stay
/// as written, so a Windows path reads as it does in Settings, and the text
/// is cut to a finding's 500 characters with `…`.
fn setup_text(text: &str) -> String {
    let shown = plain_inline(text);
    if shown.chars().count() <= 500 {
        return shown;
    }
    let (cut, _) = shown
        .char_indices()
        .nth(499)
        .expect("more than 500 characters");
    format!("{}…", &shown[..cut])
}

/// The engine program cannot be found or trusted. `field` is `settings/llama_server_path` for a Settings path, else `engine`.
pub(crate) fn setup_engine_unavailable(field: &str, text: &str) -> Decision {
    setup_refusal(
        "ion cannot find an engine program it can run, so it starts no server.",
        field,
        None,
        text,
    )
}
/// ion never serves on `host`, or `host` is not an address of this computer.
pub(crate) fn setup_bind_unavailable(host: &str, text: &str) -> Decision {
    setup_refusal(
        "ion cannot serve on this address, so it does not start this launch.",
        "host",
        Some(host),
        text,
    )
}
/// ion's key check fails: on `extra_args` for the launch's own key option, on `engine` for ion's key file.
pub(crate) fn setup_key_unverified(field: &str, text: &str) -> Decision {
    setup_refusal(
        "ion cannot verify the engine API key for this launch, so it does not start it.",
        field,
        None,
        text,
    )
}
/// Something already owns `endpoint` (`host:port`).
pub(crate) fn setup_port_taken(endpoint: &str, text: &str) -> Decision {
    setup_refusal(
        "Something else already uses this port, so ion cannot start a server on it.",
        "port",
        Some(endpoint),
        text,
    )
}

pub(crate) fn setup_port_reserved(endpoint: &str, text: &str) -> Decision {
    setup_refusal(
        "Windows reserves this port for other programs, so ion cannot start a server on it.",
        "port",
        Some(endpoint),
        text,
    )
}

/// `^[a-z0-9][a-z0-9._-]{0,63}$`
pub(crate) fn valid_extension_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    id.chars().count() <= 64
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// `[a-z0-9_]{1,64}`
fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Splits `extensions/<id>/<key>` after checking both parts.
fn extension_field(field: &str) -> Option<(&str, &str)> {
    let rest = field.strip_prefix("extensions/")?;
    let (id, key) = rest.split_once('/')?;
    (valid_extension_id(id) && valid_name(key)).then_some((id, key))
}

/// A watch warning is a single, nonblank display line, with the same
/// character and length limits as a stop headline.
pub(crate) fn valid_warning(text: &str) -> bool {
    text.len() <= MAX_HEADLINE * 4
        && !text.trim().is_empty()
        && check_text("warning", text, 1, MAX_HEADLINE).is_ok()
}

/// Why a provider's `text`, named `what`, is invalid, if it is: it holds
/// fewer than `min` or more than `max` characters, or a character that is
/// not `showable`, which ion would otherwise write into a message, record
/// or log line.
fn check_text(what: &str, text: &str, min: usize, max: usize) -> Result<(), String> {
    let len = text.chars().count();
    if len < min || len > max {
        return Err(format!("{what} must hold {min} to {max} characters"));
    }
    if !text.chars().all(showable) {
        return Err(format!(
            "{what} holds a control, format or line-break character"
        ));
    }
    Ok(())
}

fn validate_findings(findings: &[Finding]) -> Result<(), String> {
    if findings.len() > MAX_FINDINGS {
        return Err(format!("more than {MAX_FINDINGS} findings"));
    }
    for f in findings {
        // As documented on `Finding::field`: a config field, `settings/<field>`, or
        // `extensions/<id>/<key>`; a Settings field may also be an extension value.
        let name = f.field.strip_prefix("settings/").unwrap_or(&f.field);
        if !valid_name(name) && extension_field(name).is_none() {
            return Err("a finding names an unknown field".into());
        }
        if let Some(v) = &f.value {
            check_text("finding value", v, 0, MAX_SHORT)?;
        }
        if let Some(l) = &f.limit {
            check_text("finding limit", l, 0, 64)?;
        }
        check_text("finding text", &f.text, 1, 500)?;
    }
    Ok(())
}

fn validate_tables(tables: &[WorkingTable]) -> Result<(), String> {
    if tables.len() > MAX_TABLES {
        return Err(format!("more than {MAX_TABLES} working tables"));
    }
    for t in tables {
        check_text("working title", &t.title, 0, MAX_SHORT)?;
        if t.rows.len() > MAX_ROWS {
            return Err(format!("more than {MAX_ROWS} rows in a working table"));
        }
        for r in &t.rows {
            check_text("working label", &r.label, 0, MAX_SHORT)?;
            check_text("working value", &r.value, 0, MAX_SHORT)?;
        }
    }
    Ok(())
}

fn validate_action(action: &Action) -> Result<(), String> {
    check_text("action label", &action.label, 1, 80)?;
    if action.patch.is_empty() || action.patch.len() > MAX_PATCHES {
        return Err(format!("an action needs 1 to {MAX_PATCHES} patch entries"));
    }
    for p in &action.patch {
        check_text("patch field", &p.field, 1, 200)?;
        validate_patch(&p.field, &p.value)?;
    }
    Ok(())
}

fn validate_patch(field: &str, value: &serde_json::Value) -> Result<(), String> {
    let (name, in_settings) = match field.strip_prefix("settings/") {
        Some(rest) => (rest, true),
        None => (field, false),
    };
    if extension_field(name).is_some() {
        return Ok(());
    }
    let bad = || format!("the value for {field} is not allowed");
    let int = || value.as_i64().ok_or_else(bad);
    match name {
        "port" if !in_settings => {
            if (1..=65535).contains(&int()?) {
                Ok(())
            } else {
                Err(bad())
            }
        }
        // Both are u32 fields of the server config and Settings.
        "ctx_size" => {
            if value.is_null() || u32::try_from(int()?).is_ok() {
                Ok(())
            } else {
                Err(bad())
            }
        }
        "threads" => {
            if value.is_null()
                || int()
                    .ok()
                    .is_some_and(|n| n >= 1 && u32::try_from(n).is_ok())
            {
                Ok(())
            } else {
                Err(bad())
            }
        }
        "n_gpu_layers" => {
            if value.is_null() || int().ok().is_some_and(|n| i32::try_from(n).is_ok()) {
                Ok(())
            } else {
                Err(bad())
            }
        }
        "extra_args" => {
            if value.is_null()
                || value
                    .as_str()
                    .is_some_and(|text| text.chars().all(showable))
            {
                Ok(())
            } else {
                Err(bad())
            }
        }
        _ => Err(format!("the field {field} cannot be patched")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn example() -> Decision {
        Decision::refuse("Refused by policy: example.")
            .blocking_save()
            .with_finding(
                Finding::new("ctx_size", "Example finding.")
                    .with_value("65536")
                    .with_provenance(Provenance::Launch)
                    .with_limit("example_limit"),
            )
            .with_action(Action::new("Use 4,096").set("ctx_size", json!(4096)))
            .with_working(WorkingTable::new("Working").row("Example", "1"))
    }
    #[test]
    fn decision_golden_json_is_stable() {
        assert_eq!(
            serde_json::to_string(&Decision::admit()).unwrap(),
            r#"{"outcome":"admit","transient":false,"blocks_save":false,"headline":"","findings":[],"actions":[],"working":[]}"#
        );
        assert_eq!(
            serde_json::to_string(&example()).unwrap(),
            r#"{"outcome":"refuse","transient":false,"blocks_save":true,"headline":"Refused by policy: example.","findings":[{"field":"ctx_size","value":"65536","provenance":"launch","limit":"example_limit","text":"Example finding."}],"actions":[{"label":"Use 4,096","patch":[{"field":"ctx_size","value":4096}]}],"working":[{"title":"Working","rows":[{"label":"Example","value":"1"}]}]}"#
        );
        assert_eq!(
            serde_json::to_string(&StopReason::new("Stopped by policy: example.").immediate())
                .unwrap(),
            r#"{"headline":"Stopped by policy: example.","findings":[],"working":[],"immediate":true}"#
        );
    }
    #[test]
    fn validation_refuses_malformed_decisions() {
        assert!(Decision::admit().validate().is_ok() && example().validate().is_ok());
        assert!(Decision::refuse("x")
            .with_action(Action::new("a").set("extensions/example.policy/flavor", json!("plain")))
            .validate()
            .is_ok());
        assert!(Decision::refuse("x")
            .with_action(
                Action::new("a")
                    .set("settings/ctx_size", json!(8192))
                    .set("settings/extensions/example.policy/flavor", json!("plain"))
            )
            .validate()
            .is_ok());
        // No action allows a web page to read the answers.
        for field in ["allowed_web_pages", "settings/allowed_web_pages"] {
            let action = Action::new("a").set(field, json!("https://a.example"));
            assert!(Decision::refuse("x")
                .with_action(action)
                .validate()
                .is_err());
        }
        // Nor does one switch the usage figures on.
        for field in ["metrics", "settings/metrics"] {
            let action = Action::new("a").set(field, json!(true));
            assert!(Decision::refuse("x")
                .with_action(action)
                .validate()
                .is_err());
        }
        // A finding may mark a Settings field, as its field documentation says.
        for field in [
            "settings/ctx_size",
            "settings/n_gpu_layers",
            "settings/extensions/example.policy/flavor",
        ] {
            assert!(
                Decision::refuse("x")
                    .with_finding(Finding::new(field, "names a Settings field"))
                    .validate()
                    .is_ok(),
                "{field}"
            );
        }
        for field in [
            "settings/",
            "settings/ctx size",
            "settings/settings/ctx_size",
            "settings/extensions/example.policy",
        ] {
            assert!(
                Decision::refuse("x")
                    .with_finding(Finding::new(field, "unknown"))
                    .validate()
                    .is_err(),
                "{field}"
            );
        }
        for bad in [
            Decision::refuse(""),
            Decision::refuse("x").transient().blocking_save(),
            Decision::admit().transient(),
            Decision::admit().with_action(Action::new("a").set("ctx_size", json!(1))),
            Decision::refuse("x").with_action(Action::new("a").set("model_path", json!("m"))),
            Decision::refuse("x").with_action(Action::new("a").set("settings/port", json!(8080))),
            Decision::refuse("x").with_action(Action::new("a").set("port", json!(0))),
            Decision::refuse("x")
                .with_action(Action::new("a").set("extensions/example.policy", json!(1))),
            Decision::refuse("h".repeat(301)),
            Decision::refuse("x").with_finding(Finding::new("ctx size", "spaces")),
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        let mut many = Decision::refuse("x");
        for _ in 0..4 {
            many = many.with_action(Action::new("a").set("threads", json!(2)));
        }
        assert!(many.validate().is_err() && StopReason::new("").validate().is_err());
        // A format or line separator character fails like a control character:
        // in a headline, in a finding and in a stop's headline.
        let texts = ["x\u{202e}y", "x\u{2028}y"];
        let mut accepted: Vec<String> = texts
            .iter()
            .flat_map(|text| {
                [
                    Decision::refuse(*text),
                    Decision::refuse("x").with_finding(Finding::new("ctx_size", *text)),
                ]
            })
            .filter(|d| d.validate().is_ok())
            .map(|d| format!("{d:?}"))
            .collect();
        accepted.extend(
            texts
                .iter()
                .filter(|text| StopReason::new(**text).validate().is_ok())
                .map(|text| format!("stop reason {text:?}")),
        );
        assert!(accepted.is_empty(), "{accepted:#?}");
        // ctx_size and threads are u32 fields of the server config and Settings.
        for field in [
            "ctx_size",
            "threads",
            "settings/ctx_size",
            "settings/threads",
        ] {
            let set = |value: serde_json::Value| {
                Decision::refuse("x")
                    .with_action(Action::new("a").set(field, value))
                    .validate()
            };
            assert!(
                set(json!(u32::MAX)).is_ok() && set(json!(8_589_934_592u64)).is_err(),
                "{field}"
            );
        }
    }
    #[test]
    fn patches_reject_hidden_characters_and_options_have_one_truncation_marker() {
        for field in ["extra_args", "settings/extra_args"] {
            for bad in ["--alias a\nb", "--alias a\0b", "--alias a\u{202e}b"] {
                assert!(validate_patch(field, &json!(bad)).is_err());
            }
            for ok in [
                json!(null),
                json!("--alias plain"),
                json!(r"--model C:\models\x.gguf"),
            ] {
                assert!(validate_patch(field, &ok).is_ok());
            }
        }
        let shown = shown_option(&format!("--{} value", "x".repeat(80)));
        assert_eq!(shown.matches('…').count(), 1);
    }
    #[test]
    fn patch_integer_bounds_and_extension_ids_are_explicit() {
        for (field, min, max) in [
            ("n_gpu_layers", i32::MIN as i64, i32::MAX as i64),
            ("threads", 1, u32::MAX as i64),
            ("ctx_size", 0, u32::MAX as i64),
        ] {
            for field in [field.to_string(), format!("settings/{field}")] {
                for value in [json!(min), json!(max), json!(null)] {
                    assert!(validate_patch(&field, &value).is_ok(), "{field}: {value}");
                }
                for value in [
                    json!(min - 1),
                    json!(max + 1),
                    json!(1.5),
                    json!("1"),
                    json!(true),
                ] {
                    assert!(validate_patch(&field, &value).is_err(), "{field}: {value}");
                }
            }
        }
        for id in ["a".into(), "1.a_b-c".into(), "a".repeat(64)] {
            assert!(valid_extension_id(&id), "{id}");
        }
        for id in [
            "".into(),
            "_a".into(),
            "-a".into(),
            ".a".into(),
            "A".into(),
            "a b".into(),
            "a\n".into(),
            "é".into(),
            "a".repeat(65),
        ] {
            assert!(!valid_extension_id(&id), "{id:?}");
        }
    }
    #[test]
    fn decision_collection_and_label_limits_accept_the_boundary_only() {
        for (count, valid) in [(MAX_FINDINGS, true), (MAX_FINDINGS + 1, false)] {
            let mut d = Decision::refuse("x");
            d.findings = vec![Finding::new("threads", "x"); count];
            assert_eq!(d.validate().is_ok(), valid);
        }
        for (count, valid) in [(MAX_ACTIONS, true), (MAX_ACTIONS + 1, false)] {
            let mut d = Decision::refuse("x");
            d.actions = vec![Action::new("Set").set("threads", json!(1)); count];
            assert_eq!(d.validate().is_ok(), valid);
        }
        for (count, valid) in [(0, false), (MAX_PATCHES, true), (MAX_PATCHES + 1, false)] {
            let mut a = Action::new("Set");
            a.patch = vec![
                Patch {
                    field: "threads".into(),
                    value: json!(1)
                };
                count
            ];
            assert_eq!(validate_action(&a).is_ok(), valid);
        }
        for (count, valid) in [(MAX_TABLES, true), (MAX_TABLES + 1, false)] {
            assert_eq!(
                validate_tables(&vec![WorkingTable::new("T"); count]).is_ok(),
                valid
            );
        }
        for (count, valid) in [(MAX_ROWS, true), (MAX_ROWS + 1, false)] {
            let mut t = WorkingTable::new("T");
            t.rows = vec![
                WorkingRow {
                    label: "L".into(),
                    value: "V".into()
                };
                count
            ];
            assert_eq!(validate_tables(&[t]).is_ok(), valid);
        }
        for (label, valid) in [
            ("".into(), false),
            ("a".repeat(80), true),
            ("a".repeat(81), false),
            ("x\ny".into(), false),
        ] {
            assert_eq!(
                validate_action(&Action::new(label).set("threads", json!(1))).is_ok(),
                valid
            );
        }
    }
    #[test]
    fn a_decision_names_its_outcome() {
        for text in ["{}", r#"{"error":"unavailable"}"#] {
            assert!(serde_json::from_str::<Decision>(text).is_err(), "{text}");
        }
        let refusal: Decision =
            serde_json::from_str(r#"{"outcome":"refuse","headline":"x"}"#).unwrap();
        assert_eq!(refusal, Decision::refuse("x"));
        assert!(
            refusal.findings.is_empty() && refusal.actions.is_empty() && refusal.working.is_empty()
        );
        let legacy: Decision =
            serde_json::from_str(r#"{"outcome":"admit","id":"unused"}"#).unwrap();
        assert_eq!(legacy, Decision::admit());
        assert!(serde_json::to_value(legacy).unwrap().get("id").is_none());
    }
    #[test]
    fn the_strictest_decision_wins_and_ties_keep_the_first() {
        let first = Decision::refuse("first").transient();
        assert_eq!(
            strictest(vec![
                Decision::admit(),
                first.clone(),
                Decision::refuse("second").transient()
            ])
            .headline,
            "first"
        );
        assert_eq!(
            strictest(vec![first, Decision::refuse("hard")]).headline,
            "hard"
        );
        assert_eq!(
            strictest(vec![
                Decision::refuse("hard"),
                Decision::refuse("save").blocking_save()
            ])
            .headline,
            "save"
        );
        assert_eq!(
            strictest(vec![Decision::admit(), Decision::admit_watched("w")]).outcome,
            Outcome::AdmitWatched
        );
        assert_eq!(strictest(Vec::new()), Decision::admit());
        assert_eq!(Decision::default(), Decision::admit());
        assert_eq!(Provenance::ExtraArgsLaunch.label(), "Extra arguments");
        assert_eq!(Provenance::IonDefault.label(), "ion default");
        assert_eq!(
            serde_json::to_string(&Provenance::IonDefault).unwrap(),
            r#""ion_default""#
        );
        assert_eq!(
            serde_json::from_str::<Provenance>(r#""ion_default""#).unwrap(),
            Provenance::IonDefault
        );
    }
    #[test]
    fn core_failures_carry_limit_names() {
        let limit = |d: &Decision| d.findings.iter().find_map(|f| f.limit.clone());
        for d in [
            provider_failed("x"),
            provider_unreadable("x", "why"),
            provider_cancelled("x"),
            watched_without_watch("x"),
        ] {
            assert_eq!(
                limit(&d).as_deref(),
                Some(LIMIT_PROVIDER_FAILURE),
                "{}",
                d.headline
            );
            assert!(d.validate().is_ok());
        }
        for d in [
            registration_problem("p"),
            missing_extension("x"),
            untrusted_policy("/p", "why"),
        ] {
            assert_eq!(limit(&d).as_deref(), Some(LIMIT_SETUP), "{}", d.headline);
        }
        for d in [
            provider_timed_out("x"),
            provider_not_called("x"),
            provider_busy("x"),
            option_list_unavailable(),
        ] {
            assert!(d.transient && limit(&d).is_none(), "{}", d.headline);
        }
    }
    #[test]
    fn setup_refusals_carry_the_setup_limit_and_pass_validation() {
        let long = format!("{}\nend", "x".repeat(900));
        for d in [
            setup_engine_unavailable(
                "settings/llama_server_path",
                "llama-server not found at D:\\e\\llama-server.exe (set in Settings).",
            ),
            setup_engine_unavailable("engine", &long),
            setup_bind_unavailable(
                "192.0.2.1",
                "192.0.2.1:8080 is not an address of this computer.",
            ),
            setup_key_unverified(
                "extra_args",
                "Non-loopback serving requires a verifiable engine API key.",
            ),
            setup_key_unverified(
                "engine",
                "Engine key: existing file must have the current user as owner",
            ),
            setup_port_taken(
                "127.0.0.1:8080",
                "127.0.0.1:8080 is already in use by another program.",
            ),
            setup_port_reserved(
                "127.0.0.1:49200",
                "Windows reserves 127.0.0.1:49200 for other programs.",
            ),
        ] {
            assert!(
                d.is_refusal() && !d.transient && !d.blocks_save,
                "{}",
                d.headline
            );
            assert_eq!(d.source, None, "ion's core, not a provider");
            assert_eq!(d.findings.len(), 1, "{}", d.headline);
            assert_eq!(
                d.findings[0].limit.as_deref(),
                Some(LIMIT_SETUP),
                "{}",
                d.headline
            );
            assert!(d.validate().is_ok(), "{}: {:?}", d.headline, d.validate());
        }
        let cut = setup_engine_unavailable("engine", &long);
        assert!(cut.findings[0].text.chars().count() == 500 && cut.findings[0].text.ends_with('…'));
        assert!(!cut.findings[0].text.contains('\n'), "one line");
        assert_eq!(
            setup_engine_unavailable(
                "settings/llama_server_path",
                "llama-server not found at D:\\e\\llama-server.exe (set in Settings)."
            )
            .findings[0]
                .text,
            "llama-server not found at D:\\e\\llama-server.exe (set in Settings).",
            "a Windows path reads as it does in Settings, with single backslashes",
        );
        assert_eq!(
            setup_engine_unavailable("engine", "a\r\nb\u{202e}c").findings[0].text,
            "a  b c",
            "line breaks and format characters become spaces"
        );
        let port = setup_port_taken("127.0.0.1:8080", "t");
        assert_eq!(
            (
                port.findings[0].field.as_str(),
                port.findings[0].value.as_deref()
            ),
            ("port", Some("127.0.0.1:8080"))
        );
        assert_eq!(
            setup_bind_unavailable("192.0.2.1", "t").findings[0].field,
            "host"
        );
    }
    #[test]
    fn the_limit_names_are_fixed() {
        assert_eq!(
            [
                LIMIT_UNMEASURED,
                LIMIT_REDUCED_CONTEXT,
                LIMIT_CHECKING_FILES,
                LIMIT_PROVIDER_FAILURE,
                LIMIT_SETUP
            ],
            [
                "unmeasured",
                "reduced_context",
                "checking_files",
                "provider_failure",
                "setup"
            ],
        );
    }
    #[test]
    fn only_control_format_and_line_separator_characters_are_not_showable() {
        // The first and last character of each range of Unicode's Cc, Cf, Zl
        // and Zp characters.
        let hidden = [
            '\0',
            '\u{1f}',
            '\u{7f}',
            '\u{9f}',
            '\n',
            '\u{1b}',
            '\u{85}',
            '\u{2028}',
            '\u{2029}',
            '\u{ad}',
            '\u{600}',
            '\u{605}',
            '\u{61c}',
            '\u{6dd}',
            '\u{70f}',
            '\u{890}',
            '\u{891}',
            '\u{8e2}',
            '\u{180e}',
            '\u{200b}',
            '\u{200f}',
            '\u{202a}',
            '\u{202e}',
            '\u{2060}',
            '\u{2064}',
            '\u{2066}',
            '\u{206a}',
            '\u{206f}',
            '\u{feff}',
            '\u{fff9}',
            '\u{fffb}',
            '\u{110bd}',
            '\u{110cd}',
            '\u{13430}',
            '\u{1343f}',
            '\u{1bca0}',
            '\u{1bca3}',
            '\u{1d173}',
            '\u{1d17a}',
            '\u{e0001}',
            '\u{e0020}',
            '\u{e0041}',
            '\u{e007f}',
        ];
        let shown = [
            'a', 'Z', '0', ' ', '-', '_', '=', '"', '…', 'é', 'ß', '中', '\u{606}', '\u{2010}',
            '\u{202f}', '\u{2070}', '\u{fffc}',
        ];
        let wrong: Vec<String> = hidden
            .iter()
            .filter(|&&c| showable(c))
            .map(|c| format!("{c:?} is showable"))
            .chain(
                shown
                    .iter()
                    .filter(|&&c| !showable(c))
                    .map(|c| format!("{c:?} is not showable")),
            )
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
    #[test]
    fn shown_text_never_shows_a_character_showable_rejects() {
        // `{:?}`, which escapes the text, must escape each of them.
        let raw: Vec<String> = (0..=0x10ffff_u32)
            .filter_map(char::from_u32)
            .filter(|&c| !showable(c))
            .filter(|&c| shown_text(&format!("x{c}")).contains(c))
            .map(|c| format!("{c:?}"))
            .collect();
        assert!(raw.is_empty(), "{raw:?}");
    }
    #[test]
    fn shown_text_escapes_what_it_cannot_show_as_given() {
        // A bidirectional, zero-width or line separator character is escaped
        // like a control character, so it cannot reorder or hide the text.
        let wrong: Vec<String> = [
            ("--x", "--x"),
            ("a\nb", r#""a\nb""#),
            ("--x\u{202e}y", r#""--x\u{202e}y""#),
            ("a\u{2028}b", r#""a\u{2028}b""#),
            ("x\u{200b}", r#""x\u{200b}""#),
            ("x\u{2066}", r#""x\u{2066}""#),
            ("x\u{feff}", r#""x\u{feff}""#),
            ("x\u{61c}", r#""x\u{61c}""#),
            ("x\u{ad}", r#""x\u{ad}""#),
            ("x\u{206a}", r#""x\u{206a}""#),
            ("x\u{e0041}", r#""x\u{e0041}""#),
        ]
        .into_iter()
        .filter_map(|(text, shown)| {
            let got = shown_text(text);
            (got != shown).then(|| format!("{text:?} gives {got:?}"))
        })
        .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
