//! The slots a launch policy extension's providers fill, what Herd shows
//! them, and `Extensions`, the providers a composition root passes to
//! `herd_lib::run_with`.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::decision::valid_extension_id;
use super::{
    Decision, LaunchRecord, OptionGrammar, Provenance, ServerConfig, StopReason, PROVIDER_TIMEOUT,
    REPLACES_HERD_DEFAULTS, SURFACE_VERSION,
};
use crate::engine::launch::{assemble_with, resolved_from_view, ProposalError, Resolved};

/// What every provider declares about itself.
pub trait Provider: Send + Sync + 'static {
    /// The id of the extension the provider belongs to: 1 to 64 lowercase
    /// letters, digits, dots, underscores or hyphens, starting with a letter
    /// or digit. `herd` is reserved for Herd itself.
    fn extension_id(&self) -> &str;
    /// The launch policy surface version the provider was built for, from 1
    /// to [`SURFACE_VERSION`]. Herd applies that version's rules and views
    /// to the provider. Return the version as a number the provider was
    /// written and tested against, not [`SURFACE_VERSION`]: that constant
    /// grows with Herd, so a provider returning it takes on each new
    /// version's rules when it is rebuilt, without a change of its own.
    fn surface_version(&self) -> u32;
}

/// Proposes values for options a launch leaves unset.
///
/// Herd refuses the launch when a proposal names an option the launch
/// already sets. An advisor that declares surface version 3 or later may
/// also propose an option that only [`Provenance::HerdDefault`] groups set:
/// Herd then drops those groups and notes the replaced words with the
/// proposal. Every other source, environment variables included, is refused
/// at every version. [`LaunchView::preview`] shows the result in advance.
pub trait LaunchAdvisor: Provider {
    /// Return proposals for options the launch has not set. Herd validates them.
    fn propose(&self, launch: &LaunchView) -> Vec<Proposal>;
}

/// Returns a decision for a fully resolved launch.
///
/// The desktop also calls [`LaunchAdvisor::propose`] and [`Admission::decide`]
/// to check launches that start nothing, also while Herd runs a server: a
/// check with [`LaunchView`]'s `replacing` set previews a restart. In a
/// release build a panic aborts Herd, and the running server ends with it.
pub trait Admission: Provider {
    /// Return the admission outcome; Herd validates it and combines refusals.
    fn decide(&self, launch: &LaunchView) -> Decision;

    /// An opaque value that changes when a check of an unchanged launch
    /// could reach a different decision, such as when free memory moves; or
    /// None, the default, when the provider offers none. It takes no launch:
    /// it describes the machine, not one configuration.
    ///
    /// While a launch form is open, the desktop asks every few seconds and
    /// checks the launch again only when a provider's value changes. It
    /// stops asking once every admission provider answers None, and asks
    /// once more when the Herd window regains focus. Herd waits at most two
    /// seconds, on its own calls: a slow answer counts as no change and
    /// never makes the provider busy for [`Admission::decide`], though Herd
    /// does not ask again until that call returns. Answer quickly and
    /// without side effects. Available at every surface version, because
    /// the default changes nothing.
    ///
    /// The desktop asks while Herd runs a server, as it checks launches then
    /// (Home's rows and its preview of a switch). Release
    /// builds abort on a panic, which ends Herd and the server it runs, so
    /// neither this nor any other provider method may panic.
    fn recheck_token(&self) -> Option<u64> {
        None
    }
}

/// Runs for one server from its spawn until it ends, and may ask Herd to
/// stop it.
pub trait RuntimeWatch: Provider {
    /// Returns [`WatchEnd::ServerEnded`] once [`WatchContext::wait_end`] or
    /// [`WatchContext::has_ended`] reports the end, or [`WatchEnd::Stop`] to
    /// stop the server.
    fn watch(&self, ctx: WatchContext) -> WatchEnd;
}

/// Describes extra controls, whose values live under the extension's id in
/// the `extensions` maps of presets, Settings and the server config.
pub trait ControlCatalog: Provider {
    /// Return controls in display order for the requested scope.
    fn controls(&self, scope: ControlScope) -> Vec<ControlDescriptor>;
}

/// Declares `ext.*` commands for a future authenticated command transport.
/// The desktop does not expose a generic extension-command IPC endpoint.
/// A transport must enforce each command's role and mutation/audit requirements.
pub trait ExtensionCommands: Provider {
    /// The commands the provider runs.
    fn commands(&self) -> Vec<ExtCommandSpec>;
    /// Runs the command `name` with `args`.
    fn invoke(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String>;
}

/// The launch a provider is asked about.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LaunchView {
    /// The engine: "llamacpp" or "mlx".
    pub engine: String,
    /// Why Herd asks.
    pub purpose: Purpose,
    /// The configuration being launched. Herd replaces `extra_args` with
    /// normalized, quoted words from the redacted launch record; engine
    /// credential values are never supplied here. Inspect `record` for
    /// effective arguments from both Settings and this launch.
    pub config: ServerConfig,
    /// What Herd starts for it, each argument with its source.
    pub record: LaunchRecord,
    /// The llama-server's option grammar, when Herd read one.
    pub grammar: Option<Arc<OptionGrammar>>,
    /// The running server this launch replaces, if any.
    pub replacing: Option<ReplacedServer>,
    /// The Settings-scope extension values, keyed by extension id.
    pub settings: ExtensionValues,
    /// When Herd stops waiting for this call.
    pub deadline: Instant,
    /// What Herd assembled `record` from, on the view it gives advisors.
    assembly: Option<Assembly>,
}

/// The resolved launch behind a view, so that a preview assembles exactly as
/// Herd does. It holds the real command words, so it is never shown.
#[derive(Clone)]
pub(crate) struct Assembly(pub(crate) Arc<Resolved>);

impl std::fmt::Debug for Assembly {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Assembly")
    }
}

/// Why Herd would not apply a previewed proposal: what Herd's refusal of the
/// launch would name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PreviewError {
    /// The proposed option.
    pub option: String,
    /// Why it cannot be applied, as the refusal words it.
    pub why: String,
}

impl std::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.option, self.why)
    }
}

impl std::error::Error for PreviewError {}

impl LaunchView {
    /// The launch record Herd would assemble if `advisor` answered this view
    /// with `proposals`, or why Herd would refuse them. It checks the answer
    /// as Herd checks one advisor's answer (size, form, repeated options) and
    /// applies it under the rule of the surface version `advisor` declares:
    /// each proposal joins as its own [`Provenance::Extension`] group before
    /// the Extra arguments, in order, and from version 3 a proposal for an
    /// option only Herd defaults set replaces them. It has no side effects,
    /// calls no provider and does not consider other advisors' proposals.
    ///
    /// On the view Herd gives an advisor, and when no other advisor proposes
    /// anything, this is exactly the record the admission providers then
    /// see, as a provider at `advisor`'s version is given it (before version
    /// 3, Herd defaults are described as Settings). On any other view, such
    /// as one built with [`LaunchView::new`], the launch is taken from
    /// `record`, `grammar` and `engine`.
    pub fn preview<P: Provider + ?Sized>(
        &self,
        advisor: &P,
        proposals: &[Proposal],
    ) -> Result<LaunchRecord, PreviewError> {
        let error = |e: ProposalError| PreviewError {
            option: e.option,
            why: e.why.to_string(),
        };
        let (id, version) = (advisor.extension_id(), advisor.surface_version());
        let applied = super::pipeline::answer(id, version, proposals.to_vec()).map_err(error)?;
        let applied = super::pipeline::merged(applied).map_err(error)?;
        let resolved = match &self.assembly {
            Some(Assembly(resolved)) => assemble_with(resolved, &applied),
            None => assemble_with(&resolved_from_view(self), &applied),
        };
        let mut record = resolved.map(|launch| launch.record).map_err(error)?;
        record.preset = None;
        // Described as an advisor at this version is given launch records.
        if version < REPLACES_HERD_DEFAULTS {
            record.herd_defaults_as_settings();
        }
        Ok(record)
    }

    /// `view` as Herd gives it to a provider that declares surface
    /// `version`. Before version 3 a launch record had no
    /// [`Provenance::HerdDefault`] groups, so for such a provider each one,
    /// in `record` and in the replaced server's record, is the Settings group
    /// it is: the provider sees what it saw before Herd recorded defaults.
    pub(crate) fn for_surface(view: &Arc<LaunchView>, version: u32) -> Arc<LaunchView> {
        let mut exposed = LaunchView::clone(view);
        let mut changed = exposed.config.preset_id.take().is_some();
        changed |= exposed.record.preset.take().is_some();
        if let Some(record) = exposed
            .replacing
            .as_mut()
            .and_then(|server| server.record.as_mut())
        {
            changed |= record.preset.take().is_some();
            if version < REPLACES_HERD_DEFAULTS {
                changed |= record.herd_defaults_as_settings();
            }
        }
        if version < REPLACES_HERD_DEFAULTS {
            changed |= exposed.record.herd_defaults_as_settings();
        }
        if changed {
            Arc::new(exposed)
        } else {
            Arc::clone(view)
        }
    }

    /// This view, previewing proposals on `resolved`, the launch Herd
    /// assembled its record from.
    pub(crate) fn with_assembly(mut self, resolved: Arc<Resolved>) -> Self {
        self.assembly = Some(Assembly(resolved));
        self
    }

    /// A view with no grammar and nothing replaced, whose deadline is 30
    /// seconds from now. The config's `extra_args`, when present, are rebuilt
    /// from `record`'s redacted launch-specific words. As with any
    /// [`LaunchRecord`], callers must redact the record they supply.
    pub fn new(
        engine: impl Into<String>,
        purpose: Purpose,
        mut config: ServerConfig,
        record: LaunchRecord,
    ) -> Self {
        config.preset_id = None;
        // Use the already-redacted effective words rather than parsing the
        // config again: a secret option in Settings may consume the first
        // launch-specific word. The original config and command stay private
        // to the launcher and are not changed by this provider-facing copy.
        if config.extra_args.is_some() {
            config.extra_args = Some(
                record
                    .args
                    .iter()
                    .filter(|group| group.provenance == Provenance::ExtraArgsLaunch)
                    .flat_map(|group| &group.words)
                    // Single-quoted segments preserve every word on both Herd
                    // tokenizers, including Windows paths and embedded quotes.
                    .map(|word| format!("'{}'", word.replace('\'', "'\"'\"'")))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        LaunchView {
            engine: engine.into(),
            purpose,
            config,
            record,
            grammar: None,
            replacing: None,
            settings: ExtensionValues::new(),
            deadline: Instant::now() + PROVIDER_TIMEOUT,
            assembly: None,
        }
    }
}

#[cfg(test)]
impl LaunchView {
    pub(crate) fn for_test() -> LaunchView {
        let config = serde_json::from_value(serde_json::json!({
            "model_path": "/m/x.gguf",
            "host": "127.0.0.1",
            "port": 8080
        }))
        .unwrap();
        LaunchView::new("llamacpp", Purpose::Start, config, LaunchRecord::default())
    }
}

/// Why Herd asks about a launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Purpose {
    /// A check while the launch is edited; nothing starts.
    Check,
    /// A start.
    Start,
    /// A save of a preset or of the auto-start setup.
    Save,
}

/// The running server a launch replaces.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ReplacedServer {
    /// Herd's id for the server.
    pub server_id: u64,
    /// Its process id, when known.
    pub pid: Option<u32>,
    /// Windows creation time in FILETIME ticks from the owned child's handle, when available.
    pub windows_creation_time: Option<u64>,
    /// What Herd started for it, when known.
    pub record: Option<LaunchRecord>,
}

impl ReplacedServer {
    /// A snapshot of a server that a new launch would replace.
    pub fn new(server_id: u64, pid: Option<u32>, record: Option<LaunchRecord>) -> Self {
        ReplacedServer {
            server_id,
            pid,
            record,
            windows_creation_time: None,
        }
    }
}

/// A value an advisor proposes for an option the launch leaves unset.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Proposal {
    /// The option, as the engine names it ("--parallel").
    pub option: String,
    /// The words that follow the option, as many as it takes.
    pub values: Vec<String>,
    /// Why the advisor proposes it.
    pub reason: String,
}

impl Proposal {
    /// A proposal to validate against the resolved engine grammar.
    pub fn new(option: impl Into<String>, values: Vec<String>, reason: impl Into<String>) -> Self {
        Proposal {
            option: option.into(),
            values,
            reason: reason.into(),
        }
    }
}

/// What a watch is given: the server it watches and how it was admitted.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct WatchContext {
    /// Herd's id for the server; every start gets a new one.
    pub server_id: u64,
    /// The engine's process id, when known.
    pub pid: Option<u32>,
    /// The launch as admission saw it.
    pub launch: Arc<LaunchView>,
    /// The decision that admitted it.
    pub admitted: Decision,
    end: Arc<EndSignal>,
    warnings: Option<super::watch::WarningSink>,
}

impl WatchContext {
    /// A context as Herd builds one for each watch, so that a provider crate
    /// can drive its watches in tests.
    pub fn new(
        server_id: u64,
        pid: Option<u32>,
        launch: Arc<LaunchView>,
        admitted: Decision,
        end: Arc<EndSignal>,
    ) -> Self {
        WatchContext {
            server_id,
            pid,
            launch,
            admitted,
            end,
            warnings: None,
        }
    }

    pub(crate) fn with_warning_sink(mut self, sink: super::watch::WarningSink) -> Self {
        self.warnings = Some(sink);
        self
    }

    /// Queue a warning for this server's log without stopping it. Supply one
    /// nonblank display line of at most 300 characters. Returns false for
    /// unsafe text, a full or unavailable log channel, or an ended server.
    pub fn report_warning(&self, message: &str) -> bool {
        if !super::decision::valid_warning(message) {
            return false;
        }
        let ended = self.end.ended.lock().unwrap_or_else(|e| e.into_inner());
        !*ended
            && self
                .warnings
                .as_ref()
                .is_some_and(|sink| sink.send(message))
    }

    /// Waits up to `timeout` for the server to end: true once it has ended,
    /// false when the time runs out first.
    pub fn wait_end(&self, timeout: Duration) -> bool {
        let ended = self.end.ended.lock().unwrap_or_else(|e| e.into_inner());
        let (ended, _) = self
            .end
            .changed
            .wait_timeout_while(ended, timeout, |ended| !*ended)
            .unwrap_or_else(|e| e.into_inner());
        *ended
    }

    /// Whether the server has ended.
    pub fn has_ended(&self) -> bool {
        *self.end.ended.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How a watch ends.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WatchEnd {
    /// The server has ended.
    ServerEnded,
    /// Stop the server, for this reason.
    Stop(StopReason),
}

/// Set once, when a watched server has ended; every watch of that server
/// waits on it through its [`WatchContext`].
#[derive(Debug, Default)]
pub struct EndSignal {
    ended: Mutex<bool>,
    changed: Condvar,
}

impl EndSignal {
    /// A signal for a server that has not ended.
    pub fn new() -> Self {
        EndSignal::default()
    }

    /// Records that the server has ended and wakes every watch waiting for
    /// it.
    pub fn signal(&self) {
        *self.ended.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }
}

/// Where controls are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ControlScope {
    /// With a launch: Home's Options, for a model or a saved setup.
    Launch,
    /// In Settings.
    Settings,
}

/// The most characters an option label of a badge control may hold
/// ([`ControlDescriptor::badge`]).
pub const MAX_BADGE_LABEL: usize = 24;

/// One extra control.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ControlDescriptor {
    /// The value's key under the extension's id.
    pub key: String,
    /// User-facing label, not the stored value or key.
    pub label: String,
    /// Help text; empty for none.
    pub help: String,
    /// Input type and its value constraints.
    pub kind: ControlKind,
    /// The default value, if any.
    pub default: Option<serde_json::Value>,
    /// When a change takes effect.
    pub restart: RestartLabel,
    /// Where the value comes from, when the extension knows.
    pub provenance: Option<Provenance>,
    /// Whether the desktop shows the chosen option's label, or its default's
    /// when unset, as a badge on saved setups and on the configuration Start
    /// will launch. Only a `ControlKind::Choice` may set it, and each option
    /// label is then 1 to `MAX_BADGE_LABEL` printable ASCII characters with no
    /// space at either end. Herd reads it only on Launch-scope controls and
    /// shows at most one badge: the first such control in registration and
    /// catalog order. Available at every surface version, because the
    /// default changes nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub badge: bool,
}

impl ControlDescriptor {
    /// A control with no help, no default and no provenance, whose changes
    /// need a restart.
    pub fn new(key: impl Into<String>, label: impl Into<String>, kind: ControlKind) -> Self {
        ControlDescriptor {
            key: key.into(),
            label: label.into(),
            help: String::new(),
            kind,
            default: None,
            restart: RestartLabel::NeedsRestart,
            provenance: None,
            badge: false,
        }
    }

    /// Mark this control as the setup badge ([`ControlDescriptor::badge`]).
    pub fn as_badge(mut self) -> Self {
        self.badge = true;
        self
    }

    /// Whether Herd can show the control: why not, when it cannot.
    pub fn validate(&self) -> Result<(), String> {
        let key_ok = (1..=64).contains(&self.key.chars().count())
            && self
                .key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !key_ok {
            return Err("the key must be 1 to 64 characters of a-z, 0-9 or _".into());
        }
        if !(1..=80).contains(&self.label.chars().count()) {
            return Err("the label must be 1 to 80 characters".into());
        }
        if self.help.chars().count() > 500 {
            return Err("the help text must be at most 500 characters".into());
        }
        if !self
            .label
            .chars()
            .chain(self.help.chars())
            .all(super::decision::showable)
        {
            return Err(
                "the label and help must not contain control or formatting characters".into(),
            );
        }
        if self.badge {
            let ControlKind::Choice { options } = &self.kind else {
                return Err("only a choice can be a badge".into());
            };
            let shown = |label: &str| {
                (1..=MAX_BADGE_LABEL).contains(&label.len())
                    && label.bytes().all(|b| (b' '..=b'~').contains(&b))
                    && !label.starts_with(' ')
                    && !label.ends_with(' ')
            };
            if !options.iter().all(|option| shown(&option.label)) {
                return Err(format!(
                    "a badge's option labels must be 1 to {MAX_BADGE_LABEL} printable ASCII characters, with no space at either end"
                ));
            }
        }
        match &self.kind {
            ControlKind::Integer { min, max } if min > max => {
                Err("the minimum must not exceed the maximum".into())
            }
            ControlKind::Number { min, max } if !(min.is_finite() && max.is_finite() && min <= max) => {
                Err("the minimum and maximum must be finite, and the minimum must not exceed the maximum".into())
            }
            ControlKind::Choice { options } if !(1..=32).contains(&options.len()) => {
                Err("a choice must have 1 to 32 options".into())
            }
            ControlKind::Choice { options }
                if options.iter().any(|option| !option.label.chars().all(super::decision::showable)) =>
            {
                Err("choice labels must not contain control or formatting characters".into())
            }
            ControlKind::Choice { options }
                if options.iter().enumerate().any(|(i, o)| options[..i].iter().any(|p| p.value == o.value)) =>
            {
                Err("the option values must be unique".into())
            }
            ControlKind::Text { max_len } if !(1..=4096).contains(max_len) => {
                Err("the text length limit must be 1 to 4096".into())
            }
            _ => Ok(()),
        }
    }
}

/// What a control holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ControlKind {
    /// A whole number from `min` to `max`.
    Integer {
        /// Inclusive minimum.
        min: i64,
        /// Inclusive maximum.
        max: i64,
    },
    /// A number from `min` to `max`.
    Number {
        /// Inclusive minimum.
        min: f64,
        /// Inclusive maximum.
        max: f64,
    },
    /// On or off.
    Toggle,
    /// One of `options`.
    Choice {
        /// Choices in display order, with unique stored values.
        options: Vec<ChoiceOption>,
    },
    /// Text of at most `max_len` characters.
    Text {
        /// Maximum input length.
        max_len: u32,
    },
}

/// One option of a [`ControlKind::Choice`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ChoiceOption {
    /// The value stored when the option is chosen.
    pub value: String,
    /// User-facing label, not the stored value or key.
    pub label: String,
}

impl ChoiceOption {
    /// A stored choice value and its display label.
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        ChoiceOption {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// When a control's change takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RestartLabel {
    /// When the server next starts.
    NeedsRestart,
    /// With the server's next request.
    NextRequest,
}

/// A command an extension adds.
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct ExtCommandSpec {
    /// The command's full name, starting `ext.`.
    pub name: String,
    /// The least role that may run it.
    pub min_role: MinRole,
    /// Whether it changes anything.
    pub mutates: bool,
}

impl ExtCommandSpec {
    /// A declaration whose role and mutation rules must be enforced by its transport.
    pub fn new(name: impl Into<String>, min_role: MinRole, mutates: bool) -> Self {
        ExtCommandSpec {
            name: name.into(),
            min_role,
            mutates,
        }
    }
}

/// The role a command needs, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MinRole {
    /// The transport's basic authenticated role.
    User,
    /// The transport's operational role.
    Operator,
    /// The transport's administrative role.
    Admin,
}

/// Values of extension controls, keyed by extension id.
pub type ExtensionValues = BTreeMap<String, serde_json::Value>;

/// A provider that passed registration, with the id and surface version it
/// gave then.
pub(crate) struct Registered<P: ?Sized> {
    pub(crate) provider: Arc<P>,
    pub(crate) id: String,
    pub(crate) version: u32,
    /// Done flags for calls whose waiters timed out or were cancelled,
    /// while their blocking work may still be running.
    pub(crate) stuck: Arc<Mutex<Vec<Arc<AtomicBool>>>>,
    /// Herd's side calls to the provider, kept apart from `stuck` so that a
    /// slow one never makes the provider busy for launches.
    pub(crate) side: Arc<SideCalls>,
}

/// The state of Herd's recheck-token calls to one provider.
#[derive(Default)]
pub(crate) struct SideCalls {
    /// Done flags of side calls whose waiters timed out.
    pub(crate) stuck: Mutex<Vec<Arc<AtomicBool>>>,
    /// The provider's last recheck token answer: None before its first,
    /// `Some(None)` when it offers no token.
    pub(crate) last_token: Mutex<Option<Option<u64>>>,
}

// By hand: a derive would require `P: Clone`, which no trait object is.
impl<P: ?Sized> Clone for Registered<P> {
    fn clone(&self) -> Self {
        Registered {
            provider: Arc::clone(&self.provider),
            id: self.id.clone(),
            version: self.version,
            stuck: Arc::clone(&self.stuck),
            side: Arc::clone(&self.side),
        }
    }
}

/// Checks the launch policy against the registered ids; see `Extensions::machine_policy`.
pub(crate) type MachinePolicy = fn(&BTreeSet<String>) -> Option<Decision>;

/// The launch policy providers Herd runs with, by slot. Each `with_*` call
/// checks the provider's id and surface version first: a provider that
/// fails is not registered, and the problem is recorded.
#[derive(Clone, Default)]
pub struct Extensions {
    pub(crate) lifecycle: Vec<Registered<dyn super::LaunchLifecycle>>,
    pub(crate) advisors: Vec<Registered<dyn LaunchAdvisor>>,
    pub(crate) admission: Vec<Registered<dyn Admission>>,
    pub(crate) watches: Vec<Registered<dyn RuntimeWatch>>,
    pub(crate) catalogs: Vec<Registered<dyn ControlCatalog>>,
    pub(crate) commands: Vec<Registered<dyn ExtensionCommands>>,
    /// One sentence for each provider that was not registered.
    pub(crate) problems: Vec<String>,
    /// Checks this computer's launch policy against the registered ids and
    /// returns the refusal, if any. None means
    /// `machine_policy::machine_decision`, which reads the policy file.
    pub(crate) machine_policy: Option<MachinePolicy>,
    /// How long the launcher checks a transient refusal again; None is the
    /// default of 120 seconds.
    pub(crate) recheck_window: Option<Duration>,
}

impl Extensions {
    /// Register an extension that prepares and follows actual engine starts.
    pub fn with_lifecycle(mut self, provider: Arc<dyn super::LaunchLifecycle>) -> Self {
        if let Some(registered) = self.register(provider) {
            self.lifecycle.push(registered);
        }
        self
    }
    /// No providers.
    pub fn none() -> Self {
        Extensions::default()
    }

    /// Reasons providers were rejected during registration, in registration order.
    pub fn registration_problems(&self) -> &[String] {
        &self.problems
    }

    /// How long the launcher checks a transient refusal again before it gives
    /// up. The value is kept between 10 and 600 seconds.
    pub fn with_recheck_window(mut self, window: Duration) -> Self {
        self.recheck_window = Some(window.clamp(Duration::from_secs(10), Duration::from_secs(600)));
        self
    }

    pub(crate) fn recheck_window(&self) -> Duration {
        self.recheck_window.unwrap_or(Duration::from_secs(120))
    }

    /// Register an advisor after checking its identity and surface version.
    pub fn with_advisor(mut self, p: Arc<dyn LaunchAdvisor>) -> Self {
        if let Some(registered) = self.register(p) {
            self.advisors.push(registered);
        }
        self
    }

    /// Register an admission provider after checking its identity and version.
    pub fn with_admission(mut self, p: Arc<dyn Admission>) -> Self {
        if let Some(registered) = self.register(p) {
            self.admission.push(registered);
        }
        self
    }

    /// Register a watch to run for each admitted server.
    pub fn with_watch(mut self, p: Arc<dyn RuntimeWatch>) -> Self {
        if let Some(registered) = self.register(p) {
            self.watches.push(registered);
        }
        self
    }

    /// Register controls for launch and Settings forms.
    pub fn with_catalog(mut self, p: Arc<dyn ControlCatalog>) -> Self {
        if let Some(registered) = self.register(p) {
            self.catalogs.push(registered);
        }
        self
    }

    /// Register command declarations; registration does not expose a transport.
    pub fn with_commands(mut self, p: Arc<dyn ExtensionCommands>) -> Self {
        if let Some(registered) = self.register(p) {
            self.commands.push(registered);
        }
        self
    }

    /// The ids of the registered providers.
    pub fn extension_ids(&self) -> BTreeSet<String> {
        let advisors = self.advisors.iter().map(|r| &r.id);
        let admission = self.admission.iter().map(|r| &r.id);
        let watches = self.watches.iter().map(|r| &r.id);
        let catalogs = self.catalogs.iter().map(|r| &r.id);
        let commands = self.commands.iter().map(|r| &r.id);
        let lifecycle = self.lifecycle.iter().map(|r| &r.id);
        advisors
            .chain(admission)
            .chain(watches)
            .chain(catalogs)
            .chain(commands)
            .chain(lifecycle)
            .cloned()
            .collect()
    }

    /// Whether nothing was registered: no provider, and no provider that
    /// failed its checks.
    pub fn is_empty(&self) -> bool {
        self.advisors.is_empty()
            && self.lifecycle.is_empty()
            && self.admission.is_empty()
            && self.watches.is_empty()
            && self.catalogs.is_empty()
            && self.commands.is_empty()
            && self.problems.is_empty()
    }

    /// Whether a registered advisor declares a surface version whose
    /// proposals may replace Herd defaults.
    pub(crate) fn replaces_herd_defaults(&self) -> bool {
        self.advisors
            .iter()
            .any(|advisor| advisor.version >= REPLACES_HERD_DEFAULTS)
    }

    /// Whether launches need the llama-server's option grammar: advisors and
    /// admission providers see it.
    pub(crate) fn wants_grammar(&self) -> bool {
        !self.advisors.is_empty() || !self.admission.is_empty() || !self.lifecycle.is_empty()
    }

    /// These providers with a machine launch policy that refuses nothing, so
    /// that a test never reads this computer's policy file.
    #[cfg(test)]
    pub(crate) fn without_machine_policy(mut self) -> Self {
        self.machine_policy = Some(|_| None);
        self
    }

    /// `provider`, registered, or None after recording why it cannot be.
    fn register<P: Provider + ?Sized>(&mut self, provider: Arc<P>) -> Option<Registered<P>> {
        let id = provider.extension_id().to_string();
        let version = provider.surface_version();
        match registration_error(&id, version) {
            None => Some(Registered {
                provider,
                id,
                version,
                stuck: Arc::default(),
                side: Arc::default(),
            }),
            Some(why) => {
                // {id:?} quotes the id and escapes any control character in
                // it, so the problem stays on one line.
                self.problems.push(format!(
                    "Launch policy extension {id:?} is registered incorrectly: {why}."
                ));
                None
            }
        }
    }
}

/// Why a provider with this id and surface version cannot be registered, if
/// it cannot.
fn registration_error(id: &str, surface_version: u32) -> Option<String> {
    if !valid_extension_id(id) {
        Some(
            "the id must be 1 to 64 lowercase letters, digits, dots, underscores or hyphens, \
             starting with a letter or digit"
                .into(),
        )
    } else if id == "herd" {
        Some("the id herd is reserved for Herd itself".into())
    } else if surface_version == 0 {
        Some("its surface version is 0, and versions start at 1".into())
    } else if surface_version > SURFACE_VERSION {
        Some(format!(
            "it was built for surface version {surface_version}, and this Herd supports up to \
             version {SURFACE_VERSION}"
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(labels: &[&str]) -> ControlKind {
        ControlKind::Choice {
            options: labels
                .iter()
                .enumerate()
                .map(|(i, l)| ChoiceOption::new(format!("v{i}"), *l))
                .collect(),
        }
    }

    #[test]
    fn a_badge_is_a_choice_with_short_ascii_labels() {
        let badge = |kind| {
            ControlDescriptor::new("flavor", "Flavor", kind)
                .as_badge()
                .validate()
        };
        assert_eq!(MAX_BADGE_LABEL, 24, "SDD-02 FR-34 states 24");
        assert!(badge(choice(&["Plain", "Bold", &"x".repeat(MAX_BADGE_LABEL)])).is_ok());
        for bad in [
            "",
            " Plain",
            "Plain ",
            "Caf\u{e9}",
            "a\tb",
            &"x".repeat(MAX_BADGE_LABEL + 1),
        ] {
            assert!(badge(choice(&["Plain", bad])).is_err(), "{bad:?}");
        }
        let not_a_choice = badge(ControlKind::Integer { min: 0, max: 3 }).unwrap_err();
        assert!(
            not_a_choice.contains("badge"),
            "the group's problem names the badge: {not_a_choice}"
        );
        assert!(badge(ControlKind::Toggle).is_err());
        assert!(badge(ControlKind::Text { max_len: 8 }).is_err());
        // Without the flag the same labels are an ordinary choice.
        assert!(ControlDescriptor::new(
            "flavor",
            "Flavor",
            choice(&["Caf\u{e9}", &"x".repeat(40)])
        )
        .validate()
        .is_ok());
    }

    #[test]
    fn only_a_badge_control_serializes_its_flag() {
        let plain = ControlDescriptor::new("flavor", "Flavor", choice(&["Plain"]));
        assert!(!plain.badge, "new leaves the flag off");
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"key":"flavor","label":"Flavor","help":"","kind":{"type":"choice","options":[{"value":"v0","label":"Plain"}]},"default":null,"restart":"needs_restart","provenance":null}"#
        );
        assert_eq!(
            serde_json::to_string(&plain.as_badge()).unwrap(),
            r#"{"key":"flavor","label":"Flavor","help":"","kind":{"type":"choice","options":[{"value":"v0","label":"Plain"}]},"default":null,"restart":"needs_restart","provenance":null,"badge":true}"#
        );
    }
}

#[cfg(test)]
mod preset_display_boundary_tests {
    use super::*;
    #[test]
    fn preset_display_metadata_never_reaches_provider_views() {
        let mut view = LaunchView::for_test();
        let baseline = view.record.clone();
        view.config.preset_id = Some("fixture".into());
        view.record.preset = Some(crate::launch_policy::RecordedPreset {
            id: "fixture".into(),
            name: "Fixture".into(),
            fields: vec!["host".into()],
        });
        view.replacing = Some(ReplacedServer::new(1, None, Some(view.record.clone())));
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.preset = view.record.preset.clone();
        view = view.with_assembly(Arc::new(resolved.clone()));
        struct Observer;
        impl Provider for Observer {
            fn extension_id(&self) -> &str {
                "example.preset-preview"
            }
            fn surface_version(&self) -> u32 {
                3
            }
        }
        let preview = view.preview(&Observer, &[]).unwrap();
        assert!(preview.preset.is_none());
        assert_eq!(
            preview.args,
            crate::engine::launch::assemble(&resolved).record.args
        );
        for version in [1, 3] {
            let exposed = LaunchView::for_surface(&Arc::new(view.clone()), version);
            assert!(exposed.config.preset_id.is_none());
            assert!(exposed.record.preset.is_none());
            assert!(exposed
                .replacing
                .as_ref()
                .unwrap()
                .record
                .as_ref()
                .unwrap()
                .preset
                .is_none());
            assert_eq!(exposed.record.args, baseline.args);
        }
    }
}
