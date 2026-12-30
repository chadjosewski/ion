use serde::{Deserialize, Serialize};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use crate::commands::presets;
use crate::paths::store_lock::{lock_store, Store};
use crate::paths::{self, DataRoot, PathSettings};
use crate::state::AppState;
use crate::{IonError, IonResult};

// ========================================================================
// Types
// ========================================================================

/// Missing keys fall back to `Settings::default()`, so older settings.json files load.
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub default_host: String,
    pub default_port: u16,
    /// Explicit llama-server binary; None searches PATH and the build trees.
    pub llama_server_path: Option<String>,
    /// llama.cpp defaults, used when a preset/config leaves them unset. Ignored by MLX.
    pub ctx_size: Option<u32>,
    pub n_gpu_layers: Option<i32>,
    pub threads: Option<u32>,
    pub extra_args: Option<String>,
    /// Add flash attention, mmap off (--load-mode none or --no-mmap) and
    /// --log-prefix, each in the form the llama-server binary's --help shows
    /// it accepts. Off adds none of them; --help still runs when ion needs the
    /// binary's option list, as for a server bound beyond loopback. Ignored by MLX.
    pub recommended_flags: bool,
    /// The web pages that may read the engine's answers, as addresses such as
    /// `http://localhost:3000` separated by spaces or commas
    /// (`engine::origins::addresses`); None or blank allows no other page.
    /// Extra arguments that set the engine's own option win.
    pub allowed_web_pages: Option<String>,
    /// Pass llama-server's `--metrics`, so monitoring tools can read its usage
    /// figures at `/metrics`, with the API key. Only when its `--help` lists
    /// the option and the Extra arguments do not give it. Ignored by MLX.
    pub metrics: bool,
    /// Whether the auto-start launcher restarts a crashed server. None means
    /// never set (a v0.1.0 install, or a machine without auto-start) and
    /// counts as on. Written only by the auto-start commands; a Save keeps
    /// the stored value.
    pub autostart_recovery: Option<bool>,
    /// Launch policy extension values, keyed by extension id.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: crate::launch_policy::ExtensionValues,
    /// The launch defaults that still hold ion's shipped value (see
    /// `ION_DEFAULTS`), worked out from the file each time it is loaded.
    /// Never stored and never sent to the desktop.
    #[serde(skip)]
    pub(crate) held_defaults: std::collections::BTreeSet<String>,
    /// The revision of the file text this copy was read from: set by
    /// `get_settings` and a save's reply, and sent back with a save, which
    /// then writes only what this copy changed. Never stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_host: "127.0.0.1".into(),
            default_port: 8080,
            llama_server_path: None,
            ctx_size: Some(if cfg!(windows) { 16384 } else { 32768 }),
            n_gpu_layers: if cfg!(windows) { None } else { Some(999) },
            threads: None,
            extra_args: None,
            recommended_flags: true,
            allowed_web_pages: None,
            metrics: false,
            autostart_recovery: None,
            extensions: Default::default(),
            held_defaults: Default::default(),
            revision: None,
        }
    }
}

// ========================================================================
// ion defaults
// ========================================================================

/// `settings.json` key recording, field by field, the shipped value a launch
/// default still holds. A field is an ion default while its key is absent,
/// which takes the shipped value, or while its stored value equals the
/// recorded one. An older build or a hand edit that changes the value makes
/// it the user's value without touching the record.
const ION_DEFAULTS: &str = "ion_defaults";
/// `settings.json` key set when the desktop first recorded ion defaults in an
/// existing file, so the app can say so once.
const DEFAULTS_NOTICE: &str = "defaults_notice";

/// The launch-default fields that can hold ion's shipped value on this platform.
pub fn ion_default_fields() -> &'static [&'static str] {
    if cfg!(windows) {
        &["ctx_size"]
    } else {
        &["ctx_size", "n_gpu_layers"]
    }
}

impl Settings {
    fn field_value(&self, field: &str) -> Option<serde_json::Value> {
        match field {
            "ctx_size" => self.ctx_size.map(Into::into),
            "n_gpu_layers" => self.n_gpu_layers.map(Into::into),
            _ => None,
        }
    }

    /// Whether every launch on `host` reads the engine's `--help`: to add the
    /// options of a switch that is on, or for the key check of a server that
    /// listens beyond loopback.
    pub(crate) fn launch_reads_help(&self, host: &str) -> bool {
        self.recommended_flags || self.metrics || !crate::net::is_loopback(host)
    }

    /// Whether `field` still holds ion's shipped default in the loaded file.
    /// A launch then records its value as `Provenance::IonDefault`.
    #[cfg_attr(target_os = "macos", allow(dead_code))] // MLX takes no launch default from Settings
    pub(crate) fn holds_ion_default(&self, field: &str) -> bool {
        self.held_defaults.contains(field)
    }
}

type Marks = std::collections::BTreeMap<String, serde_json::Value>;

/// Which launch defaults hold ion's shipped value, for the desktop.
#[derive(Debug, Serialize, PartialEq)]
pub struct IonDefaults {
    /// The fields holding ion's shipped default, with their values.
    pub fields: Marks,
    /// Each field Use ion default can restore on this platform, with its shipped value.
    pub shipped: Marks,
    /// ion recorded its defaults in an existing file and has not yet said so.
    pub notice: bool,
}

fn shipped_values() -> Marks {
    let shipped = Settings::default();
    ion_default_fields()
        .iter()
        .filter_map(|&field| Some((field.to_string(), shipped.field_value(field)?)))
        .collect()
}

fn known_default_field(field: &str) -> IonResult<()> {
    if ion_default_fields().contains(&field) {
        Ok(())
    } else {
        Err(IonError::validation(format!("{field} has no ion default on this platform. Choose a field listed under ion defaults.")))
    }
}

/// A settings object as written: its top-level keys in file order, each
/// value's text verbatim, duplicates included. A marker write changes only
/// the entries it sets, so other keys keep their order and their values keep
/// their text (large or exponent numbers too); only the spacing between
/// entries is rewritten.
#[derive(Default)]
struct RawDocument(Vec<(String, Box<serde_json::value::RawValue>)>);

impl<'de> Deserialize<'de> for RawDocument {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> serde::de::Visitor<'de> for Entries {
            type Value = RawDocument;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<RawDocument, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(RawDocument(entries))
            }
        }
        deserializer.deserialize_map(Entries)
    }
}

impl Serialize for RawDocument {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut object = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            object.serialize_entry(key, value)?;
        }
        object.end()
    }
}

impl RawDocument {
    fn parse(text: &str) -> IonResult<Self> {
        serde_json::from_str(text).map_err(settings_parse_error)
    }

    fn contains_key(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }

    fn raw(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, raw)| raw.get())
    }

    /// The parsed value of a known key. The last occurrence wins.
    fn value(&self, key: &str) -> Option<serde_json::Value> {
        self.raw(key).and_then(|raw| serde_json::from_str(raw).ok())
    }

    fn nested_object(&self, key: &str) -> Option<Self> {
        self.raw(key).and_then(|raw| serde_json::from_str(raw).ok())
    }

    /// Sets `key` in place of its first entry, or adds it at the end, and
    /// drops any later duplicate. An entry that already parses to `value`
    /// keeps its text.
    fn set(&mut self, key: &str, value: &serde_json::Value) -> IonResult<()> {
        if self.value(key).as_ref() == Some(value)
            && self.0.iter().filter(|(k, _)| k == key).count() == 1
        {
            return Ok(());
        }
        self.replace_raw(key, value)
    }

    fn replace_raw(&mut self, key: &str, value: &impl Serialize) -> IonResult<()> {
        let raw = serde_json::value::to_raw_value(value).map_err(settings_serialization_error)?;
        match self.0.iter().position(|(k, _)| k == key) {
            Some(first) => {
                self.0[first].1 = raw;
                let mut seen = false;
                self.0
                    .retain(|(k, _)| k != key || !std::mem::replace(&mut seen, true));
            }
            None => self.0.push((key.to_string(), raw)),
        }
        Ok(())
    }

    fn to_bytes(&self) -> IonResult<Vec<u8>> {
        if self.0.is_empty() {
            return Ok(b"{}".to_vec());
        }
        let mut entries = Vec::with_capacity(self.0.len());
        for (key, raw) in &self.0 {
            let key = serde_json::to_string(key).map_err(settings_serialization_error)?;
            entries.push(format!("  {key}: {}", raw.get()));
        }
        Ok(format!("{{\n{}\n}}", entries.join(",\n")).into_bytes())
    }
}

/// The settings file as it stands before a marker write.
struct Previous {
    typed: Settings,
    document: RawDocument,
    existed: bool,
}

impl Previous {
    fn parse(text: &str) -> Result<Self, serde_json::Error> {
        Ok(Self {
            typed: serde_json::from_str(text)?,
            document: serde_json::from_str(text)?,
            existed: true,
        })
    }

    fn read(text: Option<&str>) -> IonResult<Self> {
        match text {
            Some(text) => Self::parse(text).map_err(settings_parse_error),
            None => Ok(Self {
                typed: Settings::default(),
                document: RawDocument(Vec::new()),
                existed: false,
            }),
        }
    }

    /// The fields holding ion's shipped default, with their values. An
    /// absent key takes the shipped value, so it is an ion default whatever
    /// the record says. A stored value counts while it equals its record
    /// entry; with no record (a missing or older file), while it equals this
    /// platform's shipped value, the rule the desktop's one-time record
    /// applies. Computed from the file alone, so any reader gets the same
    /// answer without writing.
    fn marks(&self) -> Marks {
        let shipped = Settings::default();
        let record = self.document.nested_object(ION_DEFAULTS);
        ion_default_fields()
            .iter()
            .filter_map(|&field| {
                let value = self.typed.field_value(field)?;
                let marked = !self.document.contains_key(field)
                    || if self.document.contains_key(ION_DEFAULTS) {
                        record
                            .as_ref()
                            .and_then(|record| record.value(field))
                            .as_ref()
                            == Some(&value)
                    } else {
                        shipped.field_value(field).as_ref() == Some(&value)
                    };
                marked.then(|| (field.to_string(), value))
            })
            .collect()
    }

    /// The notice a write keeps: as stored, or for an older file, set when it
    /// holds ion defaults, as the one-time record would have set it.
    fn notice(&self, marks: &Marks) -> bool {
        match self.document.value(DEFAULTS_NOTICE) {
            Some(serde_json::Value::Bool(notice)) => notice,
            _ => self.existed && !self.document.contains_key(ION_DEFAULTS) && !marks.is_empty(),
        }
    }

    /// The record to write: the stored one, with only this platform's fields
    /// replaced by `marks`. Entries for fields this build or platform does not
    /// know stay, so a settings file shared with another platform or build
    /// keeps them.
    fn record(&self, marks: &Marks) -> IonResult<RawDocument> {
        let mut record = self
            .document
            .nested_object(ION_DEFAULTS)
            .unwrap_or_default();
        for &field in ion_default_fields() {
            match marks.get(field) {
                Some(value) => record.set(field, value)?,
                None => record.0.retain(|(key, _)| key != field),
            }
        }
        Ok(record)
    }
}

/// Check the same document format used by Settings reads without writing.
pub(crate) fn validate_settings_document(text: &str) -> Result<(), serde_json::Error> {
    Previous::parse(text).map(drop)
}

/// `document` with only the two marker keys set.
fn with_markers(
    mut document: RawDocument,
    record: RawDocument,
    notice: bool,
) -> IonResult<Vec<u8>> {
    document.replace_raw(ION_DEFAULTS, &record)?;
    document.set(DEFAULTS_NOTICE, &serde_json::Value::Bool(notice))?;
    document.to_bytes()
}

/// The one-time record for a file written before it existed, or None when
/// nothing is written: a blank file, one that does not load, or one that
/// already has a record. Only the marker keys are added; no value changes.
fn migrated_document(contents: &str) -> Option<Vec<u8>> {
    if contents.trim().is_empty() {
        return None;
    }
    let previous = Previous::read(Some(contents)).ok()?;
    if previous.document.contains_key(ION_DEFAULTS) {
        return None;
    }
    let marks = previous.marks();
    let record = previous.record(&marks).ok()?;
    with_markers(previous.document, record, !marks.is_empty()).ok()
}

/// A Save: the merged settings, with the record kept only for fields whose
/// value this save leaves unchanged and that `drop` does not name.
fn saved_document(text: Option<&str>, settings: &Settings, drop: &[String]) -> IonResult<Vec<u8>> {
    let previous = Previous::read(text)?;
    let mut marks = previous.marks();
    let notice = previous.notice(&marks);
    marks.retain(|field, _| {
        !drop.iter().any(|d| d == field)
            && previous.typed.field_value(field) == settings.field_value(field)
    });
    let record = previous.record(&marks)?;
    let mut document = previous.document;
    merge_settings(&mut document, settings)?;
    with_markers(document, record, notice)
}

/// Keep: `field` becomes the user's value. An absent key is written out, so
/// a later change to the shipped value cannot change it. None: nothing to do.
fn kept_document(text: Option<&str>, field: &str) -> IonResult<Option<Vec<u8>>> {
    known_default_field(field)?;
    let previous = Previous::read(text)?;
    let mut marks = previous.marks();
    let notice = previous.notice(&marks);
    if marks.remove(field).is_none() {
        return Ok(None);
    }
    let record = previous.record(&marks)?;
    let mut document = previous.document;
    if !document.contains_key(field) {
        if let Some(value) = previous.typed.field_value(field) {
            document.set(field, &value)?;
        }
    }
    with_markers(document, record, notice).map(Some)
}

/// Use ion default: `field` gets the shipped value back, recorded as ion's.
fn restored_document(text: Option<&str>, field: &str) -> IonResult<Option<Vec<u8>>> {
    known_default_field(field)?;
    let shipped = Settings::default().field_value(field).ok_or_else(|| {
        IonError::internal(format!(
            "ion's shipped default for {field} is unavailable. Restart ion and try again."
        ))
    })?;
    let previous = Previous::read(text)?;
    let mut marks = previous.marks();
    let notice = previous.notice(&marks);
    let recorded = previous
        .document
        .nested_object(ION_DEFAULTS)
        .and_then(|record| record.value(field))
        .as_ref()
        == Some(&shipped);
    if text.is_none() || (marks.get(field) == Some(&shipped) && recorded) {
        return Ok(None);
    }
    marks.insert(field.into(), shipped.clone());
    let record = previous.record(&marks)?;
    let mut document = previous.document;
    document.set(field, &shipped)?;
    with_markers(document, record, notice).map(Some)
}

/// The notice has been shown. None: nothing to do.
fn dismissed_document(text: Option<&str>) -> IonResult<Option<Vec<u8>>> {
    let previous = Previous::read(text)?;
    let marks = previous.marks();
    if !previous.notice(&marks) {
        return Ok(None);
    }
    let record = previous.record(&marks)?;
    with_markers(previous.document, record, false).map(Some)
}

/// Login auto-start state: LaunchAgent, systemd user unit or Windows scheduled task.
#[derive(Debug, Serialize)]
pub struct AutostartStatus {
    pub kind: String, // "launchagent" | "systemd" | "scheduledtask" | "unsupported"
    pub installed: bool,
    pub path: String,
    pub label: String,
    /// Verified endpoint readiness, separate from the native service state.
    pub loaded: bool,
    /// Native launcher state, distinct from an engine endpoint becoming ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_running: Option<bool>,
    pub bound_preset_name: Option<String>,
    /// The bound preset's id, from the same binding as its name. The name is
    /// the one it had when bound; the id still matches after a rename.
    pub bound_preset_id: Option<String>,
    /// systemd: the installed unit as `systemctl --user show` reports it; None
    /// when the user manager cannot be reached.
    pub unit: Option<unit::UnitState>,
    /// systemd: why the Linux-AMD TUI's llama-server.service conflicts with
    /// ion's unit, when it is enabled or running.
    pub conflict: Option<String>,
    /// systemd: how long each start of the unit waits for llama-server and
    /// the model to appear, in seconds.
    pub file_wait_secs: Option<u64>,
    /// The launcher restarts a crashed server (`launcher::recovery_enabled`);
    /// false when not installed. Filled in by the auto-start commands.
    pub recovery: bool,
    /// Scheduled task and LaunchAgent: the launcher's exit code when it is
    /// not running and its last run failed (`launcher::failed_exit_code`),
    /// for example after recovery used up its restarts. None when it runs,
    /// never ran, stopped normally or the scheduler could not say. systemd
    /// reports a failed run through `unit`.
    pub failed_exit_code: Option<i32>,
    /// Scheduled task: why auto-start needs the user; `installed` is false then.
    pub problem: Option<AutostartProblem>,
    /// The bound preset's options that nobody has confirmed, so the next
    /// sign-in start is refused. Filled in by the auto-start commands.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unconfirmed_options: Vec<String>,
}

/// A scheduled task that does not fit ion's record. ion changes neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum AutostartProblem {
    /// The task under ion's name is not the one ion registered.
    NotIons,
    /// ion's record says installed, but no task is registered.
    Missing,
}

/// Note shown after auto-start registers. Installing never starts a server.
pub(crate) const INSTALLED_NOTE: &str = "Installed. It starts at your next sign-in.";

/// What `install_autostart` did.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AutostartInstall {
    /// Installed. `note` says when the server starts if it did not start now.
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "linux", windows)),
        allow(dead_code)
    )]
    Installed {
        autostart: AutostartStatus,
        note: Option<String>,
    },
    /// Nothing changed: the Linux-AMD TUI's llama-server.service is enabled or
    /// running. Install again with `confirm_conflict` to go ahead anyway.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    ConfirmConflict {
        autostart: AutostartStatus,
        conflict: String,
    },
    /// Nothing changed: a launch policy extension refused the install.
    Refused {
        autostart: Option<AutostartStatus>,
        status_error: Option<String>,
        decision: crate::launch_policy::Decision,
    },
}

/// A status-read failure must not hide the decision that prevented a write.
fn refused_install(
    decision: crate::launch_policy::Decision,
    status: IonResult<AutostartStatus>,
) -> AutostartInstall {
    let (autostart, status_error) = match status {
        Ok(status) => (Some(status), None),
        Err(_) => (None, Some("Auto-start status could not be read. Refresh Settings to check it; no job was changed.".into())),
    };
    AutostartInstall::Refused {
        autostart,
        status_error,
        decision,
    }
}

/// ion's auto-start job, found serving on a port.
#[derive(Debug, Serialize)]
pub struct AutostartServer {
    /// "ion-llm.service" (Linux) or "com.ion-llm.app" (macOS).
    pub label: String,
    pub preset_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EnvironmentInfo {
    pub models_dir: String,
    /// Python venv used by mlx_lm (macOS only).
    pub venv_path: Option<String>,
    /// Resolved llama-server binary (llama.cpp platforms only).
    pub llama_server_path: Option<String>,
    pub presets_path: String,
    pub settings_path: String,
    pub app_version: String,
    pub log_dir: String,
    /// Whether the file sink is currently available.
    pub file_log: bool,
}

#[cfg(test)]
#[test]
fn environment_info_keeps_existing_fields_and_adds_logging_status() {
    let info = EnvironmentInfo {
        models_dir: "models".into(),
        venv_path: Some("venv".into()),
        llama_server_path: None,
        presets_path: "presets.json".into(),
        settings_path: "settings.json".into(),
        app_version: "1.2.3".into(),
        log_dir: "logs".into(),
        file_log: true,
    };
    assert_eq!(
        serde_json::to_value(info).unwrap(),
        serde_json::json!({
            "models_dir": "models", "venv_path": "venv", "llama_server_path": null,
            "presets_path": "presets.json", "settings_path": "settings.json",
            "app_version": "1.2.3", "log_dir": "logs", "file_log": true,
        })
    );
}

// ========================================================================
// Storage helpers
// ========================================================================

#[derive(Default)]
struct SettingsDiagnostics {
    recovered: bool,
    defaults_failed: bool,
}

/// Runs `operation` under the storage mutex and `root`'s cross-process
/// settings lock, taken before the settings location is resolved.
fn with_settings_storage<T>(
    root: &DataRoot,
    operation: impl FnOnce(&mut SettingsDiagnostics) -> IonResult<T>,
) -> IonResult<T> {
    use crate::logging::{event, Component};
    use tracing::Level;
    let mut diagnostics = SettingsDiagnostics::default();
    let result = {
        let _storage = paths::storage_mutex().lock().map_err(storage_lock_error)?;
        let _settings = lock_store(root, Store::Settings)?;
        operation(&mut diagnostics)
    };
    if diagnostics.recovered {
        event(
            Level::WARN,
            Component::Settings,
            "Recovered corrupt settings.",
            None,
        );
    }
    if diagnostics.defaults_failed {
        event(
            Level::WARN,
            Component::Settings,
            "Could not record ion defaults in settings.",
            None,
        );
    }
    result
}

#[cfg(test)]
#[test]
fn recovery_records_a_static_settings_warning() {
    use crate::commands::models::test_dirs::TempDir;
    use crate::logging::tests::{test_events, test_logs};

    let temp = TempDir::new("fr13-settings-recovery");
    let logs = temp.path().join("logs");
    let _logs = test_logs(&logs);
    let settings = temp.path().join("settings-private-name.json");
    fs::write(&settings, b"{invalid private-settings-content").unwrap();
    let root = crate::paths::root_tests::fixed(temp.path());
    with_settings_storage(&root, |diagnostics| {
        prepare_desktop_settings_at(diagnostics, &settings, true)
    })
    .unwrap();
    with_settings_storage(&root, |diagnostics| {
        prepare_desktop_settings_at(diagnostics, &settings, true)
    })
    .unwrap();
    let events = test_events(&logs);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["message"], "Recovered corrupt settings.");
    assert_eq!(events[0]["component"], "settings");
    assert!(!events[0].to_string().contains("private"));
}

#[cfg(test)]
#[test]
fn a_failed_defaults_record_is_reported_once_after_the_storage_guard() {
    use crate::commands::models::test_dirs::TempDir;
    use crate::logging::tests::{test_events, test_logs};

    let temp = TempDir::new("fr13-settings-defaults");
    let logs = temp.path().join("logs");
    let _logs = test_logs(&logs);
    // The warning follows the operation's outcome: once on success, once on
    // a later error, and never when the record succeeded.
    let root = crate::paths::root_tests::fixed(temp.path());
    with_settings_storage(&root, |diagnostics| {
        diagnostics.defaults_failed = true;
        // The storage guard is still held here, so nothing is logged yet.
        assert!(test_events(&logs).is_empty());
        Ok(())
    })
    .unwrap();
    let failed: IonResult<()> = with_settings_storage(&root, |diagnostics| {
        diagnostics.defaults_failed = true;
        Err(IonError::internal("private-defaults-error-canary".into()))
    });
    assert!(failed.is_err());
    with_settings_storage(&root, |_| Ok(())).unwrap();
    let events = test_events(&logs);
    let messages: Vec<_> = events
        .iter()
        .map(|event| event["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        messages,
        [
            "Could not record ion defaults in settings.",
            "Could not record ion defaults in settings."
        ]
    );
    assert!(events
        .iter()
        .all(|event| event["component"] == "settings" && event["level"] == "WARN"));
    assert!(!format!("{events:?}").contains("canary"));
}

/// Only a missing unconfigured file is treated as absent.
fn read_settings_bytes(path: &Path, configured: bool) -> IonResult<Option<Vec<u8>>> {
    match paths::read_store(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !configured => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(IonError::not_found(format!(
            "The configured settings file {} is missing. Reconnect its drive or restore the file.",
            path.display()
        ))),
        Err(e) => Err(IonError::io(path, e)),
        Ok(contents) => Ok(Some(contents)),
    }
}

/// Strict text read. An unconfigured blank file reads like an absent file.
fn read_settings_text(path: &Path, configured: bool) -> IonResult<Option<String>> {
    let text = read_settings_bytes(path, configured)?
        .map(String::from_utf8)
        .transpose()
        .map_err(|error| {
            IonError::io(
                path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, error.utf8_error()),
            )
        })?;
    Ok(text.filter(|text| configured || !text.trim().is_empty()))
}

/// The caller holds the storage mutex. Only a complete read followed by a
/// decode failure can authorize quarantining the file.
fn read_settings_text_recovering(
    diagnostics: &mut SettingsDiagnostics,
    path: &Path,
    configured: bool,
) -> IonResult<Option<String>> {
    let Some(bytes) = read_settings_bytes(path, configured)? else {
        return Ok(None);
    };
    let corrupt = match String::from_utf8(bytes) {
        Ok(text) => {
            if !configured && text.trim().is_empty() {
                return Ok(None);
            }
            if Previous::read(Some(&text)).is_ok() {
                return Ok(Some(text));
            }
            text.into_bytes()
        }
        Err(error) => error.into_bytes(),
    };
    let replacement = saved_document(None, &Settings::default(), &[])?;
    paths::recovery::recover_at(path, &corrupt, &replacement)?;
    diagnostics.recovered = true;
    read_settings_text(path, configured)
}

fn parse_settings(text: Option<&str>) -> IonResult<Settings> {
    match text {
        None => Ok(Settings::default()),
        Some(text) => serde_json::from_str(text).map_err(settings_parse_error),
    }
}

fn settings_parse_error(error: serde_json::Error) -> IonError {
    IonError::internal(format!("Cannot read settings JSON: {error}. Correct the settings file or restore it from a backup."))
}

fn settings_serialization_error(error: impl std::fmt::Display) -> IonError {
    IonError::internal(format!(
        "Cannot encode settings: {error}. Restart ion and try again."
    ))
}

/// Read-only for every caller, the sign-in launcher included. The fields
/// that hold ion defaults are worked out in memory by the rule the
/// desktop's record follows (`Previous::marks`), so the launcher gets the
/// same answer without writing.
/// This does not acquire the storage mutex. Callers taking a multi-store
/// snapshot hold it across location selection and reads.
pub(crate) fn load_settings_at(
    path: &Path,
    configured: Option<&PathSettings>,
) -> IonResult<Settings> {
    load_with_text_at(path, configured).map(|(settings, _)| settings)
}

/// `load_settings_at`, with the text the Settings were read from.
fn load_with_text_at(
    path: &Path,
    configured: Option<&PathSettings>,
) -> IonResult<(Settings, Option<String>)> {
    let text = read_settings_text(path, configured.is_some())?;
    let settings = settings_from_text(text.as_deref(), configured)?;
    Ok((settings, text))
}

fn settings_from_text(
    text: Option<&str>,
    configured: Option<&PathSettings>,
) -> IonResult<Settings> {
    let previous = Previous::read(text)?;
    let held_defaults = previous.marks().into_keys().collect();
    let mut settings = previous.typed;
    settings.held_defaults = held_defaults;
    // A revision names the text, so a "revision" key in the file is no revision.
    settings.revision = None;
    if let Some(configured) = configured {
        settings.llama_server_path = configured.llama_server_path.clone();
    }
    Ok(settings)
}

fn settings_location(root: &DataRoot) -> IonResult<(PathBuf, Option<PathSettings>)> {
    let configured = paths::configured(root)?;
    let path = match &configured {
        Some(configured) => PathBuf::from(&configured.settings_path),
        None => root.config_dir()?.join("settings.json"),
    };
    Ok((path, configured))
}

/// Reads Settings without the storage mutex or the settings lock. Every
/// lock-free read of Settings goes through here: one that must not wait
/// behind another storage user, or that already holds the mutex.
pub(crate) fn load_settings_internal(root: &DataRoot) -> IonResult<Settings> {
    let (path, configured) = settings_location(root)?;
    load_settings_at(&path, configured.as_ref())
}

/// The revision of a settings text: its SHA-256, or a fixed word for no file.
fn revision_of(text: Option<&str>) -> String {
    use sha2::{Digest as _, Sha256};
    match text {
        Some(text) => Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        None => "absent".into(),
    }
}

/// How many served Settings texts a state keeps for later saves to compare with.
const KEPT_BASES: usize = 8;

/// The Settings texts a state served or wrote, by revision, newest last. A
/// save sent with one of these revisions writes only what its copy changed
/// from that text.
#[derive(Default)]
pub(crate) struct SettingsBases {
    served: std::collections::VecDeque<(String, Option<String>)>,
}

impl SettingsBases {
    fn insert(&mut self, revision: String, text: Option<String>) {
        if !self.served.iter().any(|(known, _)| *known == revision) {
            if self.served.len() == KEPT_BASES {
                self.served.pop_front();
            }
            self.served.push_back((revision, text));
        }
    }

    fn text(&self, revision: &str) -> Option<Option<String>> {
        self.served
            .iter()
            .find(|(known, _)| known == revision)
            .map(|(_, text)| text.clone())
    }
}

/// `settings`, read from `text`, as served: with its revision, and recorded
/// in `bases` for a save from this copy to compare with.
fn served(
    bases: &std::sync::Mutex<SettingsBases>,
    mut settings: Settings,
    text: Option<String>,
) -> Settings {
    let revision = revision_of(text.as_deref());
    bases
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(revision.clone(), text);
    settings.revision = Some(revision);
    settings
}

/// The fields a Save writes, as `settings.json` keys. The engine path and the
/// recovery choice have their own commands, and extensions go by id.
const SAVED_FIELDS: [&str; 9] = [
    "default_host",
    "default_port",
    "ctx_size",
    "n_gpu_layers",
    "threads",
    "extra_args",
    "recommended_flags",
    "allowed_web_pages",
    "metrics",
];

/// One field a save changed that also changed on disk since its copy was read.
#[derive(Debug, Serialize, PartialEq)]
struct FieldConflict {
    /// A `SAVED_FIELDS` key, or "extension" for one extension id.
    field: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    extension_id: Option<String>,
    /// The value the copy was read with; null when that is unknown or absent.
    base: Option<serde_json::Value>,
    /// The value on disk now; null when absent.
    theirs: Option<serde_json::Value>,
    /// The value this save sent.
    yours: serde_json::Value,
}

fn settings_object(settings: &Settings) -> IonResult<serde_json::Map<String, serde_json::Value>> {
    match serde_json::to_value(settings).map_err(settings_serialization_error)? {
        serde_json::Value::Object(object) => Ok(object),
        _ => Err(settings_serialization_error("expected a settings object")),
    }
}

/// What a save writes when its copy was read from `base` (None: unknown) and
/// the file now holds `current`: the current Settings with each field the copy
/// changed from its base, and each extension id it sent, set to its value. A
/// field the copy left as it was keeps the current value. A changed field that
/// also changed on disk to another value conflicts; with no base, every sent
/// value that differs from the current one does.
fn edited_settings(
    current: Option<&str>,
    base: Option<Option<&str>>,
    incoming: &Settings,
    configured: Option<&PathSettings>,
) -> IonResult<Result<Settings, Vec<FieldConflict>>> {
    let now = Previous::read(current)?;
    let was = base.map(Previous::read).transpose()?;
    let mut target = settings_object(&now.typed)?;
    let yours = settings_object(incoming)?;
    let was_object = was
        .as_ref()
        .map(|was| settings_object(&was.typed))
        .transpose()?;
    let mut conflicts = Vec::new();
    for field in SAVED_FIELDS {
        let mine = yours.get(field).cloned().unwrap_or_default();
        let theirs = target.get(field).cloned().unwrap_or_default();
        let base = was_object
            .as_ref()
            .map(|was| was.get(field).cloned().unwrap_or_default());
        if base.as_ref() == Some(&mine) || theirs == mine {
            continue;
        }
        if base.as_ref() == Some(&theirs) {
            target.insert(field.into(), mine);
        } else {
            conflicts.push(FieldConflict {
                field,
                extension_id: None,
                base,
                theirs: Some(theirs),
                yours: mine,
            });
        }
    }
    let extensions_of = |previous: &Previous| previous.document.nested_object("extensions");
    let now_extensions = extensions_of(&now);
    let was_extensions = was.as_ref().map(extensions_of);
    let mut sent = crate::launch_policy::ExtensionValues::new();
    for (id, mine) in &incoming.extensions {
        let theirs = now_extensions.as_ref().and_then(|e| e.value(id));
        let base = was_extensions
            .as_ref()
            .map(|was| was.as_ref().and_then(|e| e.value(id)));
        let same = |a: Option<&serde_json::Value>, b: Option<&serde_json::Value>| match (a, b) {
            (Some(a), Some(b)) => same_json(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let base_is = |value: Option<&serde_json::Value>| {
            base.as_ref().is_some_and(|base| same(base.as_ref(), value))
        };
        if base_is(Some(mine)) || same(theirs.as_ref(), Some(mine)) {
            continue;
        }
        if base_is(theirs.as_ref()) {
            sent.insert(id.clone(), mine.clone());
        } else {
            conflicts.push(FieldConflict {
                field: "extension",
                extension_id: Some(id.clone()),
                base: base.flatten(),
                theirs,
                yours: mine.clone(),
            });
        }
    }
    if !conflicts.is_empty() {
        return Ok(Err(conflicts));
    }
    let mut target: Settings =
        serde_json::from_value(serde_json::Value::Object(target)).map_err(settings_parse_error)?;
    target.extensions = sent;
    target.revision = None;
    // Not an edit: Save paths owns it. As loaded, so the save is not refused.
    target.llama_server_path = settings_from_text(current, configured)?.llama_server_path;
    Ok(Ok(target))
}

/// Whether two extension values are the same, numbers by value: the desktop
/// sends `2` for a stored `2.0`.
fn same_json(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(a), Value::Number(b)) if a.is_f64() || b.is_f64() => {
            a.as_f64() == b.as_f64()
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_json(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same_json(a, b)))
        }
        _ => a == b,
    }
}

/// Nothing was written: the fields in `conflicts` changed on disk since the
/// copy was read. `current` is the file as it stands, as served.
fn settings_conflict(
    current: Settings,
    base_known: bool,
    conflicts: Vec<FieldConflict>,
) -> IonError {
    let mut facts = serde_json::Map::new();
    facts.insert("revision".into(), serde_json::json!(current.revision));
    facts.insert("base_known".into(), serde_json::json!(base_known));
    facts.insert(
        "current".into(),
        serde_json::to_value(&current).unwrap_or_default(),
    );
    facts.insert(
        "conflicts".into(),
        serde_json::to_value(&conflicts).unwrap_or_default(),
    );
    IonError::typed_conflict(
        crate::error::ConflictKind::SettingsConflict,
        "Settings changed in another window or program since this page read them, so nothing was saved. Choose which value to keep for each field, then save again.".into(),
        facts,
    )
}

/// A Save from a served copy. A copy read from the file as it stands, or a
/// save that recovered a corrupt file, saves whole, as before revisions. A
/// copy read from an older text this state served writes only the fields it
/// changed. Any other copy, one with no revision included, has an unknown
/// base: every value it sends that differs from the file conflicts, so it
/// saves only when it changes nothing on disk. A conflict writes nothing. Returns what the file then
/// holds, as served.
fn save_served(
    state: &AppState,
    incoming: &Settings,
    drop_markers: &[String],
) -> IonResult<Settings> {
    let root = &state.data_root;
    with_settings_storage(root, |diagnostics| {
        let (path, configured) = settings_location(root)?;
        if configured.is_none() {
            let dir = root.config_dir()?;
            fs::create_dir_all(&dir).map_err(|e| IonError::io(&dir, e))?;
        }
        let configured = configured.as_ref();
        let current = read_settings_text_recovering(diagnostics, &path, configured.is_some())?;
        let revision = revision_of(current.as_deref());
        let base = incoming.revision.as_deref().and_then(|r| {
            state
                .settings_bases
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .text(r)
        });
        if diagnostics.recovered || incoming.revision.as_deref() == Some(revision.as_str()) {
            write_saved(
                &path,
                configured,
                current.as_deref(),
                incoming,
                drop_markers,
            )?;
        } else {
            let base_known = base.is_some();
            match edited_settings(
                current.as_deref(),
                base.as_ref().map(Option::as_deref),
                incoming,
                configured,
            )? {
                Ok(target) => {
                    write_saved(&path, configured, current.as_deref(), &target, drop_markers)?
                }
                Err(conflicts) => {
                    let now = settings_from_text(current.as_deref(), configured)?;
                    let now = served(&state.settings_bases, now, current);
                    return Err(settings_conflict(now, base_known, conflicts));
                }
            }
        }
        let (settings, text) = load_with_text_at(&path, configured)?;
        Ok(served(&state.settings_bases, settings, text))
    })
}

#[cfg(test)]
fn save_and_reload_at(
    diagnostics: &mut SettingsDiagnostics,
    path: &Path,
    configured: Option<&PathSettings>,
    s: &Settings,
    drop_markers: &[String],
) -> IonResult<Settings> {
    save_settings_at(diagnostics, path, configured, s, drop_markers)?;
    load_settings_at(path, configured)
}

/// A whole save over the file as it stands.
#[cfg(test)]
fn save_settings_at(
    diagnostics: &mut SettingsDiagnostics,
    path: &Path,
    configured: Option<&PathSettings>,
    s: &Settings,
    drop_markers: &[String],
) -> IonResult<()> {
    let previous = read_settings_text_recovering(diagnostics, path, configured.is_some())?;
    write_saved(path, configured, previous.as_deref(), s, drop_markers)
}

/// Writes `s` over `previous`, the file as it stands. Allowed web pages ion
/// cannot use are refused, unless the file already holds them, so a file edited
/// by hand does not block a save of something else.
fn write_saved(
    path: &Path,
    configured: Option<&PathSettings>,
    previous: Option<&str>,
    s: &Settings,
    drop_markers: &[String],
) -> IonResult<()> {
    let stored = settings_from_text(previous, configured)?;
    if s.llama_server_path != stored.llama_server_path {
        return Err(IonError::conflict(
            "The engine path changed. Reload Settings and use Save paths to change it.".into(),
        ));
    }
    if s.allowed_web_pages != stored.allowed_web_pages {
        crate::engine::origins::addresses(s.allowed_web_pages.as_deref().unwrap_or_default())
            .map_err(|why| IonError::validation(format!("Allowed web pages: {why}")))?;
    }
    paths::atomic_write_store(path, &saved_document(previous, s, drop_markers)?)
}

/// The desktop's one-time record of ion defaults in an existing file. A
/// missing, blank, unloadable, read-only or already recorded file is left as
/// it is. Returns whether it wrote. Never called on the sign-in launcher's path.
///
/// Loading writes nothing the user asked for, so it must not overwrite a
/// change made by another program in the meantime, nor a file the user made
/// read-only: the file is re-read just before it is replaced, the record is
/// skipped if anything changed, and the original permissions are kept. On
/// Unix the replacement is created with at most the original read and write
/// bits; restoring the full mode afterwards would copy execute bits back.
fn record_ion_defaults_at(path: &Path) -> IonResult<bool> {
    let Ok(metadata) = fs::metadata(path) else {
        return Ok(false);
    };
    let permissions = metadata.permissions();
    if permissions.readonly() {
        return Ok(false);
    }
    let Ok(contents) = paths::read_store(path) else {
        return Ok(false);
    };
    let Ok(text) = std::str::from_utf8(&contents) else {
        return Ok(false);
    };
    let Some(bytes) = migrated_document(text) else {
        return Ok(false);
    };
    if paths::read_store(path).ok().as_deref() != Some(contents.as_slice()) {
        return Ok(false);
    }
    paths::atomic_write_store(path, &bytes)?;
    #[cfg(not(unix))]
    let _ = fs::set_permissions(path, permissions);
    Ok(true)
}

/// Desktop only: recover before recording defaults. A failed marker write
/// still leaves the file available to load.
fn prepare_desktop_settings_at(
    diagnostics: &mut SettingsDiagnostics,
    path: &Path,
    configured: bool,
) -> IonResult<()> {
    read_settings_text_recovering(diagnostics, path, configured)?;
    diagnostics.defaults_failed = record_ion_defaults_at(path).is_err();
    Ok(())
}

/// Read-only: the ion-default answer for the file as it stands.
fn ion_defaults_at(path: &Path, configured: bool) -> IonResult<IonDefaults> {
    let text = read_settings_text(path, configured)?;
    let previous = Previous::read(text.as_deref())?;
    let fields = previous.marks();
    let notice = matches!(
        previous.document.value(DEFAULTS_NOTICE),
        Some(serde_json::Value::Bool(true))
    );
    Ok(IonDefaults {
        fields,
        shipped: shipped_values(),
        notice,
    })
}

/// A marker write: `rewrite` gets the current text and returns the new file,
/// or None to leave it as it is.
fn rewrite_markers_at(
    diagnostics: &mut SettingsDiagnostics,
    path: &Path,
    configured: bool,
    rewrite: impl FnOnce(Option<&str>) -> IonResult<Option<Vec<u8>>>,
) -> IonResult<IonDefaults> {
    let text = read_settings_text_recovering(diagnostics, path, configured)?;
    if let Some(bytes) = rewrite(text.as_deref())? {
        paths::atomic_write_store(path, &bytes)?;
    }
    ion_defaults_at(path, configured)
}

fn rewrite_markers(
    root: &DataRoot,
    rewrite: impl FnOnce(Option<&str>) -> IonResult<Option<Vec<u8>>>,
) -> IonResult<IonDefaults> {
    with_settings_storage(root, |diagnostics| {
        let (path, configured) = settings_location(root)?;
        if configured.is_none() {
            let dir = root.config_dir()?;
            fs::create_dir_all(&dir).map_err(|e| IonError::io(&dir, e))?;
        }
        rewrite_markers_at(diagnostics, &path, configured.is_some(), rewrite)
    })
}

/// Sets `autostart_recovery` to what `decide` returns for the stored value and
/// leaves every other entry as it is; None from `decide` writes nothing. The
/// auto-start commands are its only writers: a Save keeps the stored value.
fn update_autostart_recovery(
    root: &DataRoot,
    decide: impl FnOnce(Option<bool>) -> Option<Option<bool>>,
) -> IonResult<()> {
    with_settings_storage(root, |diagnostics| {
        let (path, configured) = settings_location(root)?;
        if configured.is_none() {
            let dir = root.config_dir()?;
            fs::create_dir_all(&dir).map_err(|e| IonError::io(&dir, e))?;
        }
        let text = read_settings_text_recovering(diagnostics, &path, configured.is_some())?;
        let previous = Previous::read(text.as_deref())?;
        let Some(value) = decide(previous.typed.autostart_recovery) else {
            return Ok(());
        };
        let marks = previous.marks();
        let notice = previous.notice(&marks);
        let record = previous.record(&marks)?;
        let mut document = previous.document;
        document.set("autostart_recovery", &serde_json::json!(value))?;
        paths::atomic_write_store(&path, &with_markers(document, record, notice)?)
    })
}

fn merge_settings(document: &mut RawDocument, settings: &Settings) -> IonResult<()> {
    let mut updates = match serde_json::to_value(settings).map_err(settings_serialization_error)? {
        serde_json::Value::Object(updates) => updates,
        _ => return Err(settings_serialization_error("expected a settings object")),
    };
    // Save paths owns the engine path. Keep the stored entry even when
    // paths.json overrides it.
    updates.remove("llama_server_path");
    // The auto-start commands own the recovery choice; a Save sends the value
    // the page loaded, which may be stale.
    updates.remove("autostart_recovery");
    // A revision names a file text and is never stored.
    updates.remove("revision");
    if let Some(serde_json::Value::Object(sent)) = updates.remove("extensions") {
        let mut extensions = document.nested_object("extensions").unwrap_or_default();
        for (id, value) in sent {
            extensions.replace_raw(&id, &value)?;
        }
        document.replace_raw("extensions", &extensions)?;
    }
    for (key, value) in updates {
        document.set(&key, &value)?;
    }
    Ok(())
}

fn storage_lock_error(_: std::sync::PoisonError<std::sync::MutexGuard<'_, ()>>) -> IonError {
    IonError::internal("Settings storage is unavailable. Restart ion and try again.".into())
}

#[cfg(test)]
mod extension_tests {
    #[test]
    fn settings_saves_replace_only_the_extension_ids_they_send() {
        let mut settings = super::Settings::default();
        settings
            .extensions
            .insert("example.b".into(), serde_json::json!({"v": 2}));
        let merged = |previous: &str, s: &super::Settings| {
            let mut document = super::RawDocument::parse(previous).unwrap();
            super::merge_settings(&mut document, s).unwrap();
            serde_json::from_slice::<serde_json::Value>(&document.to_bytes().unwrap()).unwrap()
        };
        assert_eq!(
            merged(
                r#"{"extensions":{"example.a":{"v":1},"example.b":{"v":1}}}"#,
                &settings
            )["extensions"],
            serde_json::json!({"example.a":{"v":1},"example.b":{"v":2}})
        );
        assert_eq!(
            merged(
                r#"{"extensions":{"example.a":{"v":1}}}"#,
                &super::Settings::default()
            )["extensions"],
            serde_json::json!({"example.a":{"v":1}})
        );
        for value in [
            serde_json::json!(null),
            serde_json::json!([]),
            serde_json::json!("invalid"),
            serde_json::json!(42),
        ] {
            let previous =
                serde_json::json!({"extensions": value, "future_option": true}).to_string();
            let repaired = merged(&previous, &settings);
            assert_eq!(
                repaired["extensions"],
                serde_json::json!({"example.b":{"v":2}})
            );
            assert_eq!(repaired["future_option"], serde_json::json!(true));
        }
    }
}

#[cfg(test)]
mod data_root_tests {
    use crate::paths::root_tests::{files, temp_root};

    #[test]
    fn settings_save_under_a_fixed_root() {
        let (dir, root) = temp_root("root-settings");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let settings = super::Settings {
            default_port: 8123,
            ..super::served_settings(&state).unwrap()
        };
        super::save_served(&state, &settings, &[]).unwrap();
        assert_eq!(
            super::get_settings_sync(&state.data_root)
                .unwrap()
                .default_port,
            8123
        );
        assert_eq!(
            files(dir.path()),
            ["config/settings.json", "config/settings.lock"]
        );
    }

    #[test]
    fn a_save_refuses_web_pages_ion_cannot_use_but_not_over_a_file_that_holds_them() {
        let (_dir, root) = temp_root("root-settings-web-pages");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let save = |pages: Option<&str>, port: u16| {
            let settings = super::Settings {
                allowed_web_pages: pages.map(String::from),
                default_port: port,
                ..super::served_settings(&state).unwrap()
            };
            super::save_served(&state, &settings, &[])
        };
        let stored = || {
            let settings = super::get_settings_sync(&state.data_root).unwrap();
            (settings.allowed_web_pages, settings.default_port)
        };
        save(Some("http://localhost:3000"), 8101).unwrap();
        let kept = (Some("http://localhost:3000".to_string()), 8101);
        assert_eq!(stored(), kept);
        let refused = save(Some("http://localhost:3000 *"), 8102).unwrap_err();
        assert_eq!(
            refused.detail(),
            "Allowed web pages: Address 2 has a *. Name each page's own address."
        );
        assert_eq!(stored(), kept);
        save(None, 8103).unwrap();
        assert_eq!(stored(), (None, 8103));

        // Written by hand: another field still saves.
        let path = crate::paths::settings_path(&state.data_root).unwrap();
        std::fs::write(&path, r#"{ "allowed_web_pages": "*" }"#).unwrap();
        save(Some("*"), 8104).unwrap();
        assert_eq!(stored(), (Some("*".to_string()), 8104));
    }

    #[test]
    fn typed_web_pages_are_refused_or_come_with_what_several_need() {
        let check = |text: &str| {
            let check = super::check_web_pages(text.into());
            (check.problem.is_some(), check.note.is_some())
        };
        assert_eq!(check(""), (false, false));
        // The same address twice is one.
        for one in ["http://a", "http://a, HTTP://A:80"] {
            assert_eq!(check(one), (false, false), "{one}");
        }
        assert_eq!(check("http://a http://b *"), (true, false));
        // mlx-lm takes several.
        let llama = cfg!(not(target_os = "macos"));
        assert_eq!(check("http://a http://b"), (false, llama));
    }

    #[test]
    fn a_settings_write_waits_for_another_writer_of_the_same_root() {
        use crate::paths::store_lock::{lock_store, Store};
        let (dir, root) = temp_root("root-settings-wait");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root.clone());
        let settings = super::Settings {
            default_port: 8124,
            ..super::served_settings(&state).unwrap()
        };
        let held = lock_store(&root, Store::Settings).unwrap();
        let writer =
            std::thread::spawn(move || super::save_served(&state, &settings, &[]).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !dir.path().join("config").join("settings.json").exists(),
            "the writer waits"
        );
        drop(held);
        writer.join().unwrap().unwrap();
        assert_eq!(super::get_settings_sync(&root).unwrap().default_port, 8124);
    }
}

#[cfg(test)]
mod autostart_recovery_tests {
    use crate::commands::models::test_dirs::TempDir;
    use crate::paths::root_tests::temp_root;
    use crate::AppState;

    fn test_state() -> (TempDir, AppState) {
        let (dir, root) = temp_root("autostart-recovery");
        (
            dir,
            AppState::with_data_root(crate::Extensions::none(), root),
        )
    }

    async fn save_recovery(state: &AppState, value: Option<bool>) {
        let root = state.data_root.clone();
        super::blocking(move || super::update_autostart_recovery(&root, |_| Some(value)))
            .await
            .unwrap();
    }

    async fn recovery(state: &AppState) -> Option<bool> {
        super::get_settings(state.clone())
            .await
            .unwrap()
            .autostart_recovery
    }

    #[tokio::test]
    async fn first_install_records_recovery_off() {
        let (_dir, state) = test_state();
        super::record_new_install_recovery(&state).await.unwrap();
        assert_eq!(recovery(&state).await, Some(false));
    }

    #[tokio::test]
    async fn an_existing_choice_is_kept_on_install() {
        let (_dir, state) = test_state();
        save_recovery(&state, Some(true)).await;
        super::record_new_install_recovery(&state).await.unwrap();
        assert_eq!(recovery(&state).await, Some(true));
    }

    /// The Settings page sends the whole Settings it loaded; the toggle owns
    /// the recovery choice, so a Save with a stale value keeps the stored one.
    #[tokio::test]
    async fn a_settings_save_keeps_the_recovery_choice() {
        let (_dir, state) = test_state();
        let loaded = super::get_settings(state.clone()).await.unwrap();
        save_recovery(&state, Some(false)).await;
        let stale = super::Settings {
            default_port: 8125,
            autostart_recovery: None,
            ..loaded
        };
        let saved = super::update_settings(stale, None, state.clone())
            .await
            .unwrap();
        assert_eq!(
            (saved.default_port, saved.autostart_recovery),
            (8125, Some(false))
        );
        assert_eq!(recovery(&state).await, Some(false));
    }

    #[tokio::test]
    async fn status_recovery_is_off_until_installed_and_follows_the_setting() {
        let (_dir, state) = test_state();
        let root = &state.data_root;
        assert!(!super::recovery_for(root, false));
        assert!(super::recovery_for(root, true), "never set counts as on");
        save_recovery(&state, Some(false)).await;
        assert!(!super::recovery_for(root, true));
        save_recovery(&state, Some(true)).await;
        assert!(super::recovery_for(root, true));
    }
}

/// Two readers of one Settings file, each saving the fields it changed.
#[cfg(test)]
mod concurrent_save_tests {
    use super::Settings;
    use crate::commands::models::test_dirs::TempDir;
    use crate::paths::root_tests::temp_root;
    use crate::AppState;

    fn test_state() -> (TempDir, AppState) {
        let (dir, root) = temp_root("settings-field-edits");
        (
            dir,
            AppState::with_data_root(crate::Extensions::none(), root),
        )
    }

    fn settings_file(dir: &TempDir) -> std::path::PathBuf {
        dir.path().join("config").join("settings.json")
    }

    async fn read(state: &AppState) -> Settings {
        super::get_settings(state.clone()).await.unwrap()
    }

    async fn save(state: &AppState, settings: Settings) -> crate::IonResult<Settings> {
        super::update_settings(settings, None, state.clone()).await
    }

    fn stored(state: &AppState) -> Settings {
        super::get_settings_sync(&state.data_root).unwrap()
    }

    #[tokio::test]
    async fn a_second_readers_save_keeps_the_first_readers_port() {
        let (_dir, state) = test_state();
        let first = read(&state).await;
        let second = read(&state).await;
        save(
            &state,
            Settings {
                default_port: 9123,
                ..first
            },
        )
        .await
        .unwrap();
        save(
            &state,
            Settings {
                threads: Some(7),
                ..second
            },
        )
        .await
        .unwrap();
        let after = stored(&state);
        assert_eq!((after.default_port, after.threads), (9123, Some(7)));
    }

    #[tokio::test]
    async fn disjoint_edits_from_one_base_survive_in_both_orders() {
        for port_first in [true, false] {
            let (_dir, state) = test_state();
            let base = read(&state).await;
            let port = Settings {
                default_port: 9123,
                ..base.clone()
            };
            let threads = Settings {
                threads: Some(7),
                ..base
            };
            let (one, two) = if port_first {
                (port, threads)
            } else {
                (threads, port)
            };
            save(&state, one).await.unwrap();
            save(&state, two).await.unwrap();
            let after = stored(&state);
            assert_eq!(
                (after.default_port, after.threads),
                (9123, Some(7)),
                "port first: {port_first}"
            );
        }
    }

    /// Two ion processes on one profile: each has its own state, and so its
    /// own record of what it served.
    #[tokio::test]
    async fn two_app_states_on_one_root_merge_disjoint_edits() {
        for port_first in [true, false] {
            let (_dir, root) = temp_root("settings-two-states");
            let a = AppState::with_data_root(crate::Extensions::none(), root.clone());
            let b = AppState::with_data_root(crate::Extensions::none(), root);
            let from_a = read(&a).await;
            let from_b = read(&b).await;
            let port = Settings {
                default_port: 9123,
                ..from_a
            };
            let threads = Settings {
                threads: Some(7),
                ..from_b
            };
            if port_first {
                save(&a, port).await.unwrap();
                save(&b, threads).await.unwrap();
            } else {
                save(&b, threads).await.unwrap();
                save(&a, port).await.unwrap();
            }
            for state in [&a, &b] {
                let after = stored(state);
                assert_eq!(
                    (after.default_port, after.threads),
                    (9123, Some(7)),
                    "port first: {port_first}"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_conflicting_edit_writes_nothing_and_reports_base_theirs_and_yours() {
        let (dir, state) = test_state();
        let base = read(&state).await;
        save(
            &state,
            Settings {
                default_port: 9123,
                ..base.clone()
            },
        )
        .await
        .unwrap();
        let after_first = std::fs::read(settings_file(&dir)).unwrap();
        let refused = save(
            &state,
            Settings {
                default_port: 9200,
                threads: Some(3),
                ..base
            },
        )
        .await
        .expect_err("a second edit of the port from the same base conflicts");
        let error = serde_json::to_value(&refused).unwrap()["error"].clone();
        assert_eq!(error["code"], "conflict");
        let details = &error["details"];
        assert_eq!(details["kind"], "settings_conflict");
        assert_eq!(details["base_known"], true);
        assert_eq!(
            details["conflicts"],
            serde_json::json!([
                {"field": "default_port", "base": 8080, "theirs": 9123, "yours": 9200}
            ])
        );
        assert_eq!(details["current"]["default_port"], 9123);
        assert_eq!(
            std::fs::read(settings_file(&dir)).unwrap(),
            after_first,
            "nothing is written, the threads edit included"
        );
        assert_eq!(stored(&state).threads, None);
    }

    /// Use mine: the same edit sent again from the conflict's current copy.
    #[tokio::test]
    async fn use_mine_saves_again_from_the_conflicts_current_copy() {
        let (_dir, state) = test_state();
        let base = read(&state).await;
        save(
            &state,
            Settings {
                default_port: 9123,
                ..base.clone()
            },
        )
        .await
        .unwrap();
        let refused = save(
            &state,
            Settings {
                default_port: 9200,
                ..base
            },
        )
        .await
        .unwrap_err();
        let details = serde_json::to_value(&refused).unwrap()["error"]["details"].clone();
        let current: Settings = serde_json::from_value(details["current"].clone()).unwrap();
        assert_eq!(current.revision.as_deref(), details["revision"].as_str());
        let saved = save(
            &state,
            Settings {
                default_port: 9200,
                ..current
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.default_port, 9200);
        assert_eq!(stored(&state).default_port, 9200);
    }

    #[tokio::test]
    async fn the_same_edit_from_two_copies_is_no_conflict() {
        let (_dir, state) = test_state();
        let base = read(&state).await;
        for _ in 0..2 {
            save(
                &state,
                Settings {
                    default_port: 9123,
                    ..base.clone()
                },
            )
            .await
            .unwrap();
        }
        assert_eq!(stored(&state).default_port, 9123);
    }

    #[tokio::test]
    async fn an_extension_value_equal_by_number_to_theirs_is_no_conflict() {
        let (dir, state) = test_state();
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(
            settings_file(&dir),
            r#"{"extensions":{"edit.b":{"level":1.0}}}"#,
        )
        .unwrap();
        let copy = read(&state).await;
        let theirs = r#"{"extensions":{"edit.b":{"level":2.0}}}"#;
        std::fs::write(settings_file(&dir), theirs).unwrap();
        let mut mine = copy.clone();
        mine.extensions
            .insert("edit.b".into(), serde_json::json!({"level": 2}));
        save(&state, mine).await.unwrap();
        // Unchanged from the base by number too: not an edit.
        let again = read(&state).await;
        let mut same = again.clone();
        same.extensions
            .insert("edit.b".into(), serde_json::json!({"level": 2}));
        std::fs::write(
            settings_file(&dir),
            r#"{"extensions":{"edit.b":{"level":2.0}},"threads":3}"#,
        )
        .unwrap();
        save(&state, same).await.unwrap();
        let text = std::fs::read_to_string(settings_file(&dir)).unwrap();
        assert!(text.contains(r#""level":2.0"#), "{text}");
        assert_eq!(stored(&state).threads, Some(3));
    }

    #[test]
    fn every_settings_field_is_a_saved_field_or_has_its_own_writer() {
        let mut full = Settings {
            revision: Some("r".into()),
            ..Settings::default()
        };
        full.extensions
            .insert("edit.b".into(), serde_json::json!({"mode": "fast"}));
        let mut keys: Vec<String> = super::settings_object(&full)
            .unwrap()
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| {
                ![
                    "llama_server_path",
                    "autostart_recovery",
                    "extensions",
                    "revision",
                ]
                .contains(&key.as_str())
            })
            .collect();
        keys.sort();
        let mut saved = super::SAVED_FIELDS.map(String::from).to_vec();
        saved.sort();
        assert_eq!(
            keys, saved,
            "a new Settings field must be saved or have its own writer"
        );
    }

    /// A stale reader of `state` that sends no revision, after `writer` (this
    /// state or another on the same root) saved the port from its own copy.
    async fn a_stale_save_without_a_revision(
        state: &AppState,
        writer: &AppState,
    ) -> (Settings, crate::IonResult<Settings>) {
        let stale = Settings {
            revision: None,
            ..read(state).await
        };
        let first = read(writer).await;
        save(
            writer,
            Settings {
                default_port: 9123,
                ..first
            },
        )
        .await
        .unwrap();
        let payload = Settings {
            threads: Some(7),
            ..stale
        };
        let result = save(state, payload.clone()).await;
        (payload, result)
    }

    fn assert_base_unknown_conflict(refused: crate::IonError) {
        let details = serde_json::to_value(&refused).unwrap()["error"]["details"].clone();
        assert_eq!(details["kind"], "settings_conflict");
        assert_eq!(details["base_known"], false);
        assert_eq!(
            details["conflicts"],
            serde_json::json!([
                {"field": "default_port", "base": null, "theirs": 9123, "yours": 8080},
                {"field": "threads", "base": null, "theirs": null, "yours": 7}
            ])
        );
    }

    #[tokio::test]
    async fn a_save_without_a_revision_has_an_unknown_base_and_keeps_another_copys_port() {
        let (dir, state) = test_state();
        let (_payload, result) = a_stale_save_without_a_revision(&state, &state).await;
        let after = stored(&state);
        assert_eq!((after.default_port, after.threads), (9123, None));
        assert_base_unknown_conflict(result.unwrap_err());
        assert!(settings_file(&dir).exists());
    }

    #[tokio::test]
    async fn an_unchanged_retry_of_a_no_revision_save_after_its_conflict_still_conflicts() {
        let (_dir, root) = temp_root("settings-no-revision-retry");
        let state = AppState::with_data_root(crate::Extensions::none(), root.clone());
        let other = AppState::with_data_root(crate::Extensions::none(), root.clone());
        let (payload, result) = a_stale_save_without_a_revision(&state, &other).await;
        assert_base_unknown_conflict(result.unwrap_err());
        let file = root.config_dir().unwrap().join("settings.json");
        let before = std::fs::read(&file).unwrap();
        let retried = save(&state, payload).await;
        assert_eq!(
            stored(&state).default_port,
            9123,
            "the retry kept the other copy's port"
        );
        assert_base_unknown_conflict(retried.unwrap_err());
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    /// A revision this state never served, or one it no longer keeps: only a
    /// value equal to the stored one saves.
    #[tokio::test]
    async fn an_unknown_revision_conflicts_on_every_differing_field_and_writes_nothing() {
        let (dir, state) = test_state();
        let base = read(&state).await;
        save(
            &state,
            Settings {
                threads: Some(2),
                ..base.clone()
            },
        )
        .await
        .unwrap();
        let before = std::fs::read(settings_file(&dir)).unwrap();
        let unknown = Settings {
            revision: Some("not-served".into()),
            threads: Some(2),
            default_port: 9200,
            ..base
        };
        let refused = save(&state, unknown.clone()).await.unwrap_err();
        let details = serde_json::to_value(&refused).unwrap()["error"]["details"].clone();
        assert_eq!(details["base_known"], false);
        assert_eq!(
            details["conflicts"],
            serde_json::json!([
                {"field": "default_port", "base": null, "theirs": 8080, "yours": 9200}
            ])
        );
        assert_eq!(std::fs::read(settings_file(&dir)).unwrap(), before);
        let saved = save(
            &state,
            Settings {
                default_port: 8080,
                ..unknown
            },
        )
        .await
        .unwrap();
        assert_eq!((saved.default_port, saved.threads), (8080, Some(2)));
    }

    #[tokio::test]
    async fn an_extension_edit_conflicts_only_on_its_own_id_and_leaves_others_as_written() {
        let (dir, state) = test_state();
        let opaque = r#"{"big":12345678901234567890,"ratio":0.1000000000000000055511151231257827}"#;
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(
            settings_file(&dir),
            format!(r#"{{"extensions":{{"opaque.a":{opaque},"edit.b":{{"mode":"fast"}},"edit.c":{{"v":1}}}}}}"#),
        )
        .unwrap();
        let base = read(&state).await;
        let sending = |id: &str, value: serde_json::Value| Settings {
            extensions: [(id.to_string(), value)].into_iter().collect(),
            ..base.clone()
        };
        // Different ids from one copy both stay; the port another copy set stays.
        save(
            &state,
            Settings {
                default_port: 9123,
                extensions: Default::default(),
                ..base.clone()
            },
        )
        .await
        .unwrap();
        save(
            &state,
            sending("edit.b", serde_json::json!({"mode": "slow"})),
        )
        .await
        .unwrap();
        save(&state, sending("edit.c", serde_json::json!({"v": 2})))
            .await
            .unwrap();
        let text = std::fs::read_to_string(settings_file(&dir)).unwrap();
        let extensions = super::RawDocument::parse(&text)
            .unwrap()
            .nested_object("extensions")
            .unwrap();
        assert_eq!(
            extensions.raw("opaque.a"),
            Some(opaque),
            "an unsent id keeps its text"
        );
        assert_eq!(
            extensions.value("edit.b"),
            Some(serde_json::json!({"mode": "slow"}))
        );
        assert_eq!(
            extensions.value("edit.c"),
            Some(serde_json::json!({"v": 2}))
        );
        assert_eq!(stored(&state).default_port, 9123);
        // The same id changed again from the old copy conflicts, on that id alone.
        let refused = save(
            &state,
            sending("edit.b", serde_json::json!({"mode": "eco"})),
        )
        .await
        .unwrap_err();
        let details = serde_json::to_value(&refused).unwrap()["error"]["details"].clone();
        assert_eq!(
            details["conflicts"],
            serde_json::json!([{
                "field": "extension", "extension_id": "edit.b",
                "base": {"mode": "fast"}, "theirs": {"mode": "slow"}, "yours": {"mode": "eco"}
            }])
        );
    }

    /// The engine path, the recovery choice and the ion-default record have
    /// their own writers. A save from a copy read before they wrote keeps
    /// what they wrote, and none of them makes the save conflict.
    #[tokio::test]
    async fn owned_writers_between_read_and_save_are_kept() {
        let (dir, state) = test_state();
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(settings_file(&dir), r#"{"llama_server_path":"old-engine"}"#).unwrap();
        let base = read(&state).await;
        assert!(base.holds_ion_default("ctx_size"));
        let root = state.data_root.clone();
        super::blocking(move || {
            super::update_autostart_recovery(&root, |_| Some(Some(false)))?;
            super::rewrite_markers(&root, |text| super::kept_document(text, "ctx_size"))?;
            let path = super::settings_location(&root)?.0;
            let text = std::fs::read_to_string(&path).unwrap();
            let mut document = super::RawDocument::parse(&text)?;
            document.set("llama_server_path", &serde_json::json!("new-engine"))?;
            std::fs::write(&path, document.to_bytes()?).unwrap();
            Ok(())
        })
        .await
        .unwrap();
        let saved = save(
            &state,
            Settings {
                threads: Some(7),
                ..base
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.threads, Some(7));
        assert_eq!(saved.autostart_recovery, Some(false));
        assert_eq!(saved.llama_server_path.as_deref(), Some("new-engine"));
        assert!(!saved.holds_ion_default("ctx_size"));
    }

    #[tokio::test]
    async fn the_revision_names_the_text_and_is_never_stored() {
        let (dir, state) = test_state();
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(settings_file(&dir), r#"{"revision":"hand-written"}"#).unwrap();
        let loaded = read(&state).await;
        let text = std::fs::read_to_string(settings_file(&dir)).unwrap();
        assert_eq!(loaded.revision, Some(super::revision_of(Some(&text))));
        assert!(super::load_settings_at(&settings_file(&dir), None)
            .unwrap()
            .revision
            .is_none());
        let saved = save(
            &state,
            Settings {
                default_port: 9123,
                ..loaded
            },
        )
        .await
        .unwrap();
        let text = std::fs::read_to_string(settings_file(&dir)).unwrap();
        assert_eq!(saved.revision, Some(super::revision_of(Some(&text))));
        assert!(!text.contains(saved.revision.as_deref().unwrap()));
        let stored: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            stored["revision"], "hand-written",
            "a save leaves other keys as written"
        );
    }

    /// A conflict's values (extra arguments can hold a key) reach the page
    /// that saved, never the file log.
    #[test]
    fn a_conflicts_values_never_reach_the_file_log() {
        use crate::logging::tests::{test_events, test_logs};
        let (dir, state) = test_state();
        let logs = dir.path().join("logs");
        let _logs = test_logs(&logs);
        // A corrupt file: its recovery is logged on this thread, so the log is live.
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        std::fs::write(settings_file(&dir), "{").unwrap();
        let base = super::served_settings(&state).unwrap();
        let with_key = |key: &str| Settings {
            extra_args: Some(format!("--api-key {key}")),
            ..base.clone()
        };
        super::save_served(&state, &with_key("first-canary"), &[]).unwrap();
        let refused = super::save_served(&state, &with_key("second-canary"), &[]).unwrap_err();
        assert!(serde_json::to_string(&refused)
            .unwrap()
            .contains("second-canary"));
        let events = test_events(&logs);
        assert!(events
            .iter()
            .any(|event| event["message"] == "Recovered corrupt settings."));
        assert!(!format!("{events:?}").contains("canary"));
    }
}

// ========================================================================
// Settings commands
// ========================================================================

pub fn get_settings_sync(root: &DataRoot) -> IonResult<Settings> {
    let _storage = paths::storage_mutex().lock().map_err(storage_lock_error)?;
    load_settings_internal(root)
}

/// The desktop's settings load recovers corrupt data and records ion defaults.
/// The reply carries the revision of the text it was read from.
pub async fn get_settings(state: AppState) -> IonResult<Settings> {
    blocking(move || served_settings(&state)).await
}

fn served_settings(state: &AppState) -> IonResult<Settings> {
    let root = &state.data_root;
    with_settings_storage(root, |diagnostics| {
        let (path, configured) = settings_location(root)?;
        prepare_desktop_settings_at(diagnostics, &path, configured.is_some())?;
        let (settings, text) = load_with_text_at(&path, configured.as_ref())?;
        Ok(served(&state.settings_bases, settings, text))
    })
}

/// A Save writes the fields its copy changed since `get_settings` served it
/// (see `save_served`), and drops the ion-default record of each field whose
/// value it changes. `drop_markers` names fields whose record it drops even
/// at an unchanged value, as for a decision action's Settings patch. The reply
/// is what the file holds afterwards, read under the same storage guard: a
/// save sends only changed extension ids, and one that recovered a corrupt
/// file keeps none of the ids it did not send. A field that changed on disk
/// since the copy was read, and that the copy changed to another value, is a
/// `settings_conflict`, and nothing is written.
pub async fn update_settings(
    settings: Settings,
    drop_markers: Option<Vec<String>>,
    state: AppState,
) -> IonResult<Settings> {
    let saved = blocking({
        let state = state.clone();
        move || {
            save_served(
                &state,
                &settings,
                drop_markers.as_deref().unwrap_or_default(),
            )
        }
    })
    .await;
    forget_sign_in_after(saved, |_| true, &state.sign_in)
}

/// `update`, after which the kept sign-in answer is dropped when `saved`
/// says it saved, so the sign-in task's server is recognised again against
/// the engine program the saved Settings resolve to.
fn forget_sign_in_after<T>(
    update: IonResult<T>,
    saved: impl FnOnce(&T) -> bool,
    sign_in: &crate::commands::server::sign_in::SignIn,
) -> IonResult<T> {
    if update.as_ref().is_ok_and(saved) {
        sign_in.forget();
    }
    update
}

pub async fn get_ion_defaults(state: AppState) -> IonResult<IonDefaults> {
    let root = state.data_root.clone();
    blocking(move || {
        with_settings_storage(&root, |diagnostics| {
            let (path, configured) = settings_location(&root)?;
            prepare_desktop_settings_at(diagnostics, &path, configured.is_some())?;
            ion_defaults_at(&path, configured.is_some())
        })
    })
    .await
}

/// Keep: the field's current value becomes the user's; its value is unchanged.
pub async fn keep_setting_value(state: AppState, field: String) -> IonResult<IonDefaults> {
    let root = state.data_root.clone();
    blocking(move || rewrite_markers(&root, |text| kept_document(text, &field))).await
}

/// Use ion default: the field gets this platform's shipped value back.
pub async fn use_ion_default(state: AppState, field: String) -> IonResult<IonDefaults> {
    let root = state.data_root.clone();
    blocking(move || rewrite_markers(&root, |text| restored_document(text, &field))).await
}

pub async fn dismiss_defaults_notice(state: AppState) -> IonResult<IonDefaults> {
    let root = state.data_root.clone();
    blocking(move || rewrite_markers(&root, dismissed_document)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> IonResult<T> + Send + 'static,
) -> IonResult<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| {
        IonError::internal(format!(
            "Settings operation stopped: {e}. Restart ion and check Settings before retrying."
        ))
    })?
}

/// Does not access the selected model directory, so an offline share remains editable.
fn get_paths_internal(root: &DataRoot) -> IonResult<PathSettings> {
    if let Some(configured) = paths::configured(root)? {
        return Ok(configured);
    }
    let home = dirs::home_dir().ok_or_else(|| {
        IonError::internal(
            "The home directory is unavailable. Check your user profile and reopen ion.".into(),
        )
    })?;
    let defaults = root.config_dir()?;
    // Preserve first-run creation of the fixed bootstrap parent only.
    fs::create_dir_all(&defaults).map_err(|e| IonError::io(&defaults, e))?;
    Ok(PathSettings {
        models_dir: home.join("models").to_string_lossy().into_owned(),
        venv_path: None,
        llama_server_path: load_settings_internal(root)?.llama_server_path,
        presets_path: defaults.join("presets.json").to_string_lossy().into_owned(),
        settings_path: defaults
            .join("settings.json")
            .to_string_lossy()
            .into_owned(),
    })
}

pub async fn get_paths(state: AppState) -> IonResult<PathSettings> {
    let root = state.data_root.clone();
    blocking(move || {
        let _storage = paths::storage_mutex().lock().map_err(storage_lock_error)?;
        get_paths_internal(&root)
    })
    .await
}

/// The engine path settings.json holds where paths.json sets another, or none,
/// so it is not in use. None without paths.json, where the stored path is in
/// effect, and when the file holds no path. Read-only.
fn unused_engine_path_at(
    path: &Path,
    configured: Option<&PathSettings>,
) -> IonResult<Option<String>> {
    let Some(configured) = configured else {
        return Ok(None);
    };
    unused_engine_path_in(read_settings_text(path, true)?.as_deref(), configured)
}

/// `unused_engine_path_at` for settings text already read.
fn unused_engine_path_in(
    text: Option<&str>,
    configured: &PathSettings,
) -> IonResult<Option<String>> {
    let stored = parse_settings(text)?.llama_server_path;
    Ok(stored.filter(|stored| {
        !stored.trim().is_empty() && configured.llama_server_path.as_ref() != Some(stored)
    }))
}

/// `unused_engine_path_at` for the files in use, read under the storage lock
/// like `get_settings_sync`. The caller must not hold the lock.
pub(crate) fn unused_engine_path_sync(root: &DataRoot) -> IonResult<Option<String>> {
    let _storage = paths::storage_mutex().lock().map_err(storage_lock_error)?;
    let configured = paths::configured(root)?;
    unused_engine_path_at(&paths::settings_path(root)?, configured.as_ref())
}

/// What `unused_engine_path_at` finds; Settings offers Save paths to adopt it.
pub async fn get_unused_engine_path(state: AppState) -> IonResult<Option<String>> {
    let root = state.data_root.clone();
    blocking(move || unused_engine_path_sync(&root)).await
}

/// Removes only the `llama_server_path` entry from settings.json, and only
/// while it is still `stored`, the path the user confirmed, and still unused:
/// paths.json exists and sets another path or none. Otherwise it writes
/// nothing and refuses. The file is read once, so the entry removed is the one
/// checked. Every other entry keeps its place and its text; paths.json and the
/// presets are not touched.
fn forget_unused_engine_path_at(
    path: &Path,
    configured: Option<&PathSettings>,
    stored: &str,
) -> IonResult<()> {
    let refuse = |why: &str| {
        Err(IonError::conflict(format!(
            "{why} Nothing was changed. Refresh Settings before retrying."
        )))
    };
    let Some(configured) = configured else {
        return refuse("Without a paths file the stored engine path is the one in use.");
    };
    let text = read_settings_text(path, true)?.unwrap_or_default();
    match unused_engine_path_in(Some(&text), configured)? {
        Some(unused) if unused == stored => {}
        Some(_) => {
            return refuse(
                "The settings file now holds another engine path; the notice now names it.",
            )
        }
        None if configured.llama_server_path.as_deref() == Some(stored) => {
            return refuse("The paths file now sets this engine path, so it is in use.")
        }
        None => return refuse("The settings file holds no unused engine path."),
    }
    let mut document = RawDocument::parse(&text)?;
    document.0.retain(|(key, _)| key != "llama_server_path");
    paths::atomic_write_store(path, &document.to_bytes()?)
}

/// Forget stored path: the explicit removal of the engine path the notice
/// names. A Save never removes or changes it.
pub async fn forget_unused_engine_path(state: AppState, stored: String) -> IonResult<()> {
    let root = state.data_root.clone();
    blocking(move || {
        let _storage = paths::storage_mutex().lock().map_err(storage_lock_error)?;
        let _settings = lock_store(&root, Store::Settings)?;
        let configured = paths::configured(&root)?;
        forget_unused_engine_path_at(&paths::settings_path(&root)?, configured.as_ref(), &stored)
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PathsUpdate {
    Saved { paths: PathSettings },
    ConfirmMigration { paths: PathSettings },
}

pub async fn update_paths(
    paths: PathSettings,
    confirm_migration: bool,
    state: AppState,
) -> IonResult<PathsUpdate> {
    let admission = state.admit_paths().await?;
    if state.server.lock().await.start_blocker().is_some() {
        return Err(IonError::conflict(
            "Stop the server before changing paths.".into(),
        ));
    }
    let root = state.data_root.clone();
    let deadline = admission.deadline();
    let update = blocking(move || {
        // Keep admission locked even if the invoking window disappears during I/O.
        let _admission = admission;
        let _storage = paths::storage_by(deadline)?;
        if crate::commands::models::any_download_active() {
            return Err(IonError::conflict(
                "Wait for downloads to finish before changing paths.".into(),
            ));
        }
        // A path change copies both stores and moves them: settings, then presets.
        let _settings = lock_store(&root, Store::Settings)?;
        let _presets = lock_store(&root, Store::Presets)?;
        let paths = crate::paths::validate_paths(&root, paths)?;
        if !confirm_migration && crate::paths::migration_required(&root, &paths)? {
            return Ok(PathsUpdate::ConfirmMigration { paths });
        }
        Ok(PathsUpdate::Saved {
            paths: crate::paths::save_paths(&root, paths)?,
        })
    })
    .await;
    forget_sign_in_after(
        update,
        |update| matches!(update, PathsUpdate::Saved { .. }),
        &state.sign_in,
    )
}

pub async fn get_environment_info(state: AppState) -> IonResult<EnvironmentInfo> {
    let root = state.data_root.clone();
    blocking(move || {
        let log_dir = crate::logging::log_dir().to_string_lossy().into_owned();
        let file_log = crate::logging::file_log();
        let _storage = paths::storage_mutex().lock().map_err(storage_lock_error)?;
        let paths = get_paths_internal(&root)?;
        #[cfg(target_os = "macos")]
        let venv_path = paths.venv_path.clone().or_else(|| {
            dirs::home_dir().map(|h| {
                crate::engine::mlx::default_venv_dir(&h)
                    .to_string_lossy()
                    .into_owned()
            })
        });
        #[cfg(not(target_os = "macos"))]
        let venv_path = None;
        #[cfg(target_os = "macos")]
        let llama_server_path = None;
        #[cfg(not(target_os = "macos"))]
        let llama_server_path =
            crate::engine::llamacpp::find_llama_server(&root, paths.llama_server_path.as_deref())
                .map(|p| p.to_string_lossy().into_owned());
        Ok(EnvironmentInfo {
            models_dir: paths.models_dir,
            venv_path,
            llama_server_path,
            presets_path: paths.presets_path,
            settings_path: paths.settings_path,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            log_dir,
            file_log,
        })
    })
    .await
}

/// How Start reads an extra-arguments value (`check_extra_args`).
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct ExtraArgsCheck {
    /// Why Start would refuse it, phrased to follow "These arguments", e.g.
    /// "have an unclosed quote."; None when it would not.
    pub problem: Option<String>,
    /// Set when Start splits it into other words than at whitespace alone,
    /// as ion split extra arguments before quotes counted.
    pub resplit: Option<Resplit>,
    /// The options among them with which a model or a client can act on this
    /// computer (`option_guard`), so ion asks before a start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allows: Vec<String>,
}

/// The words of a value that splits otherwise since quotes count.
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Debug, PartialEq, Serialize)]
pub struct Resplit {
    /// The words Start passes now.
    pub now: Vec<String>,
    /// The words of the whitespace split.
    pub before: Vec<String>,
}

/// How Start reads this extra-arguments value. The forms check what is
/// typed and what was saved, so a value that worked before quotes were
/// honoured (bare JSON) is flagged before a launch fails, and a saved one
/// that splits otherwise now is pointed out.
pub async fn check_extra_args(state: AppState, value: String) -> IonResult<ExtraArgsCheck> {
    blocking(move || {
        Ok(ExtraArgsCheck {
            allows: crate::option_guard::turned_on_by(&state.data_root, &value),
            ..extra_args_check(&value)
        })
    })
    .await
}

/// How a start reads the allowed web pages in Settings (`check_web_pages`).
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct WebPagesCheck {
    /// Why ion cannot use them, as a sentence; None when it can.
    pub problem: Option<String>,
    /// What to know about usable ones, as a sentence: several addresses do not
    /// work with every llama-server. Never set for MLX.
    pub note: Option<String>,
}

pub fn check_web_pages(value: String) -> WebPagesCheck {
    use crate::engine::origins;
    let llama = cfg!(not(target_os = "macos"));
    match origins::addresses(&value) {
        Ok(pages) => WebPagesCheck {
            problem: None,
            note: (llama && pages.len() > 1).then(|| origins::SEVERAL_HINT.into()),
        },
        Err(problem) => WebPagesCheck {
            problem: Some(problem),
            note: None,
        },
    }
}

#[cfg(not(target_os = "macos"))]
fn extra_args_check(value: &str) -> ExtraArgsCheck {
    use crate::engine::llamacpp::{extra_args_words, resplit};
    match extra_args_words(value) {
        Err(why) => ExtraArgsCheck {
            problem: Some(why),
            ..Default::default()
        },
        Ok(_) => ExtraArgsCheck {
            problem: None,
            resplit: resplit(value).map(|(now, before)| Resplit { now, before }),
            allows: Vec::new(),
        },
    }
}

/// MLX accepts exact supported options; abbreviations cannot override the bind.
#[cfg(target_os = "macos")]
fn extra_args_check(value: &str) -> ExtraArgsCheck {
    ExtraArgsCheck {
        problem: crate::engine::mlx_options::words(value).err(),
        ..Default::default()
    }
}

pub async fn get_hf_auth_status() -> IonResult<crate::hf_auth::AuthStatus> {
    blocking(crate::hf_auth::status).await
}

pub async fn save_hf_token(token: String) -> IonResult<crate::hf_auth::AuthStatus> {
    blocking(move || crate::hf_auth::save_token(&token)).await
}

pub async fn clear_hf_token() -> IonResult<crate::hf_auth::AuthStatus> {
    blocking(crate::hf_auth::clear_token).await
}

pub async fn clear_all_presets(
    state: AppState,
    autostart: Option<presets::removal::AutostartAnswer>,
) -> IonResult<presets::removal::PresetRemoval> {
    presets::removal::remove(&state, presets::removal::Target::All, autostart).await
}

// ========================================================================
// Auto-start commands
// ========================================================================
//
// Async, because systemctl and launchctl block: Tauri runs synchronous
// commands on the main thread.

pub async fn get_autostart_status(state: AppState) -> IonResult<AutostartStatus> {
    #[cfg(windows)]
    {
        let mut status = autostart_status(&state.data_root).await?;
        if state.server.lock().await.snapshot().phase != crate::state::ServerPhase::Stopped {
            status.loaded = false;
        }
        Ok(with_recovery(&state.data_root, status).await)
    }
    #[cfg(not(windows))]
    {
        Ok(with_recovery(&state.data_root, autostart_status(&state.data_root).await?).await)
    }
}

/// The launcher's recovery answer for an installed job, as
/// `launcher::recovery_enabled` gives it; false when not installed. An
/// unreadable settings file means one serve, as it does for the launcher.
fn recovery_for(root: &DataRoot, installed: bool) -> bool {
    if !installed {
        return false;
    }
    let native = autostart_native_restarts(root);
    get_settings_sync(root).map_or(native, |settings| {
        crate::launcher::recovery_enabled(settings.autostart_recovery, native)
    })
}

/// `status` with `recovery` filled in.
async fn with_recovery(root: &DataRoot, mut status: AutostartStatus) -> AutostartStatus {
    let root = root.clone();
    let installed = status.installed;
    let bound = status.bound_preset_id.clone().filter(|_| installed);
    (status.recovery, status.unconfirmed_options) = blocking(move || {
        let options = bound.map(|id| unconfirmed_options(&root, &id));
        Ok((recovery_for(&root, installed), options.unwrap_or_default()))
    })
    .await
    .unwrap_or_default();
    status
}

/// The options of the setup `id` without the answer; empty also when ion
/// cannot tell.
fn unconfirmed_options(root: &DataRoot, id: &str) -> Vec<String> {
    let preset = presets::list_presets_readonly(root)
        .ok()
        .and_then(|store| store.presets.into_iter().find(|preset| preset.id == id));
    preset
        .and_then(|preset| crate::option_guard::unanswered(root, &preset).ok()?)
        .map(|needs| needs.names())
        .unwrap_or_default()
}

/// `outcome` with `recovery` filled in on the status it carries.
async fn install_with_recovery(root: &DataRoot, outcome: AutostartInstall) -> AutostartInstall {
    match outcome {
        AutostartInstall::Installed { autostart, note } => AutostartInstall::Installed {
            autostart: with_recovery(root, autostart).await,
            note,
        },
        AutostartInstall::ConfirmConflict {
            autostart,
            conflict,
        } => AutostartInstall::ConfirmConflict {
            autostart: with_recovery(root, autostart).await,
            conflict,
        },
        AutostartInstall::Refused {
            autostart: Some(autostart),
            status_error,
            decision,
        } => AutostartInstall::Refused {
            autostart: Some(with_recovery(root, autostart).await),
            status_error,
            decision,
        },
        refused @ AutostartInstall::Refused {
            autostart: None, ..
        } => refused,
    }
}

/// A first install records recovery off. A choice already made, and an
/// existing install that never had one (v0.1.0), are left as they are.
pub(crate) async fn record_new_install_recovery(state: &AppState) -> IonResult<()> {
    let root = state.data_root.clone();
    blocking(move || {
        if autostart_bound_preset_id(&root)?.is_some() {
            return Ok(());
        }
        update_autostart_recovery(&root, |stored| stored.is_none().then_some(Some(false)))
    })
    .await
}

/// Saves the recovery choice. A v0.1.0 task or unit, which still restarts
/// the launcher natively, is first rewritten for its bound preset without
/// that restart, and the choice is not saved if that fails. Newer installs
/// read the choice at each launch, so they are not rewritten.
pub async fn set_autostart_recovery(state: AppState, enabled: bool) -> IonResult<AutostartStatus> {
    let _binding = presets::removal::AUTOSTART_PRESET.lock().await;
    let root = state.data_root.clone();
    let native = blocking(move || Ok(autostart_native_restarts(&root))).await?;
    if native && autostart_status(&state.data_root).await?.installed {
        let root = state.data_root.clone();
        let preset = blocking(move || {
            let missing = || IonError::not_found("The preset auto-start is bound to is missing. Remove auto-start and install it again for an existing preset.".into());
            let id = autostart_bound_preset_id(&root)?.ok_or_else(missing)?;
            presets::list_presets_readonly(&root)?
                .presets
                .into_iter()
                .find(|preset| preset.id == id)
                .ok_or_else(missing)
        })
        .await?;
        // False only when no job is registered; nothing to rewrite then.
        rebind_autostart_impl(&state, &preset).await?;
    }
    let root = state.data_root.clone();
    blocking(move || update_autostart_recovery(&root, |_| Some(Some(enabled)))).await?;
    get_autostart_status(state).await
}

pub async fn install_autostart(
    state: AppState,
    confirm_conflict: bool,
) -> IonResult<AutostartInstall> {
    let _binding = presets::removal::AUTOSTART_PRESET.lock().await;
    // Every platform applies the persisted bind confirmation before writing or
    // registering an auto-start job. Every launcher repeats it at sign-in.
    let root = state.data_root.clone();
    let config = tokio::time::timeout(crate::commands::server::PREPARE_TIMEOUT, blocking(move || {
        let store = presets::list_presets_readonly(&root)?;
        let id = store.default_id.ok_or_else(|| IonError::not_found("There is no default preset. Set a default preset before installing auto-start.".into()))?;
        let preset = store.presets.into_iter().find(|preset| preset.id == id)
            .ok_or_else(|| IonError::not_found("The default preset is missing. Choose an existing preset as the default and try again.".into()))?;
        let config = preset.server_config();
        crate::net::validate_preset_for_autostart(&root, &preset, &config)?;
        Ok(config)
    })).await.map_err(|_| IonError::internal("The check of the auto-start preset timed out. Check that the presets file and the engine are accessible and try again.".into()))??;
    // Outside the timeout above: a check may take PREPARE_TIMEOUT plus PROVIDER_TIMEOUT.
    let handle = tokio::runtime::Handle::current();
    let ext = state.extensions.clone();
    let root = state.data_root.clone();
    if let Some(decision) =
        blocking(move || crate::commands::server::save_gate(&handle, &ext, &root, &config)).await?
    {
        let refused = refused_install(decision, autostart_status(&state.data_root).await);
        return Ok(install_with_recovery(&state.data_root, refused).await);
    }
    record_new_install_recovery(&state).await?;
    let outcome = install_autostart_impl(&state, confirm_conflict).await?;
    Ok(install_with_recovery(&state.data_root, outcome).await)
}

pub async fn uninstall_autostart(state: AppState) -> IonResult<AutostartStatus> {
    let status = uninstall_autostart_impl(&state.data_root).await?;
    Ok(with_recovery(&state.data_root, status).await)
}

/// Stop the auto-start job's server. It stays installed, so it starts again
/// at the next login.
pub async fn stop_autostart_server(state: AppState) -> IonResult<()> {
    stop_autostart_impl(&state.data_root).await
}

/// Bytes read from the end of the auto-start log; it rotates at 10 MiB.
const AUTOSTART_LOG_TAIL: u64 = 128 * 1024;
const AUTOSTART_LOG_LINES: usize = 500;

/// The last lines of the preset launcher's log (its engine's output too).
/// Read-only; a missing log is no lines, and a non-regular file is refused.
pub async fn read_autostart_log(state: AppState) -> IonResult<Vec<String>> {
    let path = state
        .data_root
        .local_data_dir()?
        .join("logs")
        .join("autostart.log");
    tokio::task::spawn_blocking(move || {
        read_log_tail(&path, AUTOSTART_LOG_TAIL, AUTOSTART_LOG_LINES)
    })
    .await
    .map_err(|_| {
        IonError::internal("Reading the auto-start log stopped. Restart ion and try again.".into())
    })?
}

fn read_log_tail(path: &std::path::Path, bytes: u64, lines: usize) -> IonResult<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(IonError::io(path, e)),
    };
    if !meta.file_type().is_file() {
        return Err(IonError::internal(format!("The auto-start log {} must be a regular file. Move the existing item before trying again.", path.display())));
    }
    let mut file = fs::File::open(path).map_err(|e| IonError::io(path, e))?;
    let start = file
        .metadata()
        .map_err(|e| IonError::io(path, e))?
        .len()
        .saturating_sub(bytes);
    file.seek(SeekFrom::Start(start))
        .map_err(|e| IonError::io(path, e))?;
    let mut buf = Vec::new();
    file.take(bytes)
        .read_to_end(&mut buf)
        .map_err(|e| IonError::io(path, e))?;
    let text = String::from_utf8_lossy(&buf);
    let mut all: Vec<&str> = text.lines().collect();
    // A tail that starts mid-file starts mid-line.
    if start > 0 && !all.is_empty() {
        all.remove(0);
    }
    let skip = all.len().saturating_sub(lines);
    Ok(all[skip..].iter().map(|line| line.to_string()).collect())
}

/// Service-manager state alone never proves ownership of a responding endpoint.
/// The preset launcher is the native main PID, while its engine owns the socket,
/// so Linux matches the listening socket's owner to the owned unit's cgroup.
/// macOS has no equivalent proof yet and reports no auto-start server.
pub(crate) async fn autostart_serving(
    root: &DataRoot,
    peer: SocketAddr,
) -> Option<AutostartServer> {
    #[cfg(target_os = "linux")]
    {
        crate::unix_autostart::serving(root, peer).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, peer);
        None
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn autostart_status(root: &DataRoot) -> IonResult<AutostartStatus> {
    crate::unix_autostart::status(root).await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn install_autostart_impl(
    state: &AppState,
    confirm_conflict: bool,
) -> IonResult<AutostartInstall> {
    crate::unix_autostart::install(state, confirm_conflict).await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn uninstall_autostart_impl(root: &DataRoot) -> IonResult<AutostartStatus> {
    crate::unix_autostart::uninstall(root).await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn rebind_autostart_impl(
    state: &AppState,
    preset: &presets::Preset,
) -> IonResult<bool> {
    crate::unix_autostart::rebind(state, preset).await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn stop_autostart_impl(root: &DataRoot) -> IonResult<()> {
    crate::unix_autostart::stop(root).await
}

/// True when the installed task or unit still asks the scheduler to restart
/// the launcher (v0.1.0). Read-only; any read problem counts as false.
pub(crate) fn autostart_native_restarts(root: &DataRoot) -> bool {
    #[cfg(windows)]
    {
        crate::task::windows::native_restarts(root)
    }
    #[cfg(target_os = "linux")]
    {
        crate::unix_autostart::native_restarts(root)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = root;
        false
    }
}

/// Read-only advisory reference lookup; no service-manager calls or side effects.
pub(crate) fn autostart_bound_preset_id(root: &DataRoot) -> IonResult<Option<String>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::unix_autostart::bound_preset_id(root)
    }
    #[cfg(windows)]
    {
        crate::task::windows::bound_preset_id(root)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = root;
        Ok(None)
    }
}

/// What ion recorded about auto-start, before the scheduler is asked for its state.
#[derive(Debug, Clone, Default)]
pub(crate) struct AutostartRecord {
    /// The presets the record and the saved definition name.
    pub presets: Vec<String>,
    /// Nothing found contradicts the record, so only a preset it names can be
    /// the one auto-start starts.
    pub settled: bool,
    /// Windows: the task the record was written for, when it is not the one
    /// looked up now, as after a rename of the account. It can still exist.
    pub other_task: Option<String>,
    /// Windows: the definition of the task registered under ion's name, when
    /// it could be read, to see what a task that is not ion's starts.
    pub definition: Option<String>,
    /// Windows: the preset that definition starts, when it shows that beyond doubt.
    pub defined_preset: Option<String>,
}

/// Clears ion's record of an auto-start that is not there any more. No task is
/// looked at or changed.
pub(crate) async fn clear_autostart_record(root: &DataRoot) -> IonResult<()> {
    #[cfg(windows)]
    {
        crate::task::windows::clear_record(root).await
    }
    // The uninstall clears only the record when the definition and the job are gone.
    #[cfg(not(windows))]
    {
        uninstall_autostart_impl(root).await.map(drop)
    }
}

/// Reads ion's record with a check cheap enough for every preset delete.
pub(crate) fn autostart_record(root: &DataRoot) -> IonResult<AutostartRecord> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::unix_autostart::record(root)
    }
    #[cfg(windows)]
    {
        crate::task::windows::record(root)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = root;
        Ok(AutostartRecord {
            settled: true,
            ..AutostartRecord::default()
        })
    }
}

/// Legacy definitions contain a model path. New definitions contain only the
/// bound preset ID, which callers resolve through autostart_bound_preset_id.
pub(crate) fn autostart_text() -> Option<String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::unix_autostart::legacy_text()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

/// ion's systemd user unit: its text, the quoting each kind of value needs,
/// and `systemctl show` parsing. Free of I/O, so it is tested on every platform.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod unit {
    use serde::Serialize;
    use std::collections::BTreeMap;

    use crate::{IonError, IonResult};

    /// A unit as `systemctl --user show` reports it.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
    pub struct UnitState {
        /// "loaded", or e.g. "not-found" before a daemon-reload.
        pub load_state: String,
        /// "active", "activating" (also between restarts), "inactive", "failed", …
        pub active_state: String,
        /// e.g. "running", "auto-restart", "dead", "failed", or "start-pre"
        /// while ExecStartPre waits for the binary and the model.
        pub sub_state: String,
        /// How the last run ended: "success", "exit-code", "signal", "timeout",
        /// "start-limit-hit", …
        pub result: String,
        /// "enabled", "disabled", "static", …; empty without a unit file.
        pub unit_file_state: String,
        /// The main process (ExecStart) ran in the unit's latest start
        /// (ExecMainPID is set). False until it runs, and after a start that
        /// failed before it, e.g. one that gave up waiting for its files.
        pub main_started: bool,
    }

    impl UnitState {
        /// Starts at login.
        pub fn enabled(&self) -> bool {
            self.unit_file_state.starts_with("enabled")
        }

        /// Running, starting, or waiting to restart after a failure.
        pub fn running(&self) -> bool {
            matches!(
                self.active_state.as_str(),
                "active" | "activating" | "reloading" | "refreshing"
            )
        }

        /// ion's unit waits for llama-server and the model: in ExecStartPre,
        /// or for its next start after one that ended before llama-server
        /// ran, e.g. one that gave up on them.
        pub fn waits_for_files(&self) -> bool {
            self.sub_state == "start-pre"
                || (self.sub_state == "auto-restart" && !self.main_started)
        }

        /// ion's unit failed before llama-server ran: its last start gave
        /// up waiting for llama-server and the model.
        pub fn gave_up_on_files(&self) -> bool {
            self.active_state == "failed" && self.start_gave_up()
        }

        /// The latest start ended before llama-server ran because it gave up
        /// on llama-server and the model: the wait ran out (exit-code) or
        /// systemd's start timeout cut it short (timeout). A start that the
        /// start limit refuses keeps the previous start's result (exit-code
        /// after give-ups, signal after a stop), so start-limit-hit is only
        /// listed for completeness. A stop during the wait (systemctl --user
        /// stop) also ends a start before llama-server runs, with "signal";
        /// that is no give-up.
        fn start_gave_up(&self) -> bool {
            !self.main_started
                && matches!(
                    self.result.as_str(),
                    "exit-code" | "timeout" | "start-limit-hit"
                )
        }
    }

    /// How long one start waits for the program and the model, in seconds;
    /// then it fails and says why in the journal.
    pub const FILE_WAIT_SECS: u64 = 300;

    /// TimeoutStartSec, just above the wait: systemd's own timeout only ends
    /// a wait that hangs, e.g. on a stuck network mount.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    const START_TIMEOUT_SECS: u64 = FILE_WAIT_SECS + 30;

    /// Restart=on-failure starts the unit again after this many seconds.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    const RESTART_SECS: u64 = 5;

    /// At most START_LIMIT_BURST starts per START_LIMIT_INTERVAL_SECS.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    const START_LIMIT_BURST: u64 = 5;
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    const START_LIMIT_INTERVAL_SECS: u64 = 3600;

    // A start that waits in vain lasts at most TimeoutStartSec, and the next
    // one comes RestartSec later. START_LIMIT_BURST of them must fit in the
    // window, or files that stay missing would keep the unit waiting without
    // end; and TimeoutStartSec must leave the wait its full time.
    const _: () = assert!(START_TIMEOUT_SECS > FILE_WAIT_SECS);
    const _: () = assert!(
        START_LIMIT_BURST * (START_TIMEOUT_SECS + RESTART_SECS) < START_LIMIT_INTERVAL_SECS
    );

    /// The ExecStartPre script, run as `sh -c WAIT_SCRIPT ion-llm-wait <seconds>
    /// <path>...`: it waits until each path exists, at most <seconds> in all,
    /// and says in the journal what it waits for and finds. When the time is
    /// up it says so and exits 1, which fails that start.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    pub const WAIT_SCRIPT: &str = "limit=$1; shift; waited=0; for f; do [ -e \"$f\" ] && continue; \
                               echo \"ion-llm: waiting up to $limit s for $f (is its drive mounted?)\"; \
                               until [ -e \"$f\" ]; do if [ \"$waited\" -ge \"$limit\" ]; then \
                               echo \"ion-llm: gave up: $f did not appear within $limit s. Mount its \
                               drive, or point ion's default preset at a model that exists and \
                               install auto-start again.\"; exit 1; fi; sleep 5; \
                               waited=$((waited + 5)); done; echo \"ion-llm: found $f\"; done";

    /// The ion-llm.service text; `program` must be absolute.
    ///
    /// There is no After=network.target: that target exists only in the
    /// system manager, and the server binds loopback by default.
    ///
    /// ExecStartPre waits for the program and `model` first: they may sit on
    /// a drive that is mounted after login (~/models linked to a data drive),
    /// and a server started before that would use up its starts at once. The
    /// wait is bounded (FILE_WAIT_SECS), so a start whose files never come,
    /// e.g. for a deleted model, fails with a journal message instead of
    /// holding its start job, and default.target's at login, forever.
    /// TimeoutStartSec is just above it; Type=simple counts the server as
    /// started as soon as ExecStart runs, so it bounds nothing else.
    ///
    /// RestartSec=5 never reaches systemd's default start limit (5 starts in
    /// 10 s), so a failing server would restart forever. systemd counts starts
    /// in fixed windows, so the window has to outlast the failing runs: with
    /// 5 starts per hour, a server that dies within about 12 minutes of each
    /// start, model load included, stops after 5 tries, while a crash now and
    /// then is still restarted. A start that gives up on its files fails and
    /// is restarted too; 5 of those fit in the hour as well, so files that
    /// stay missing stop the unit after about 25 minutes of waiting.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    pub fn unit_text(
        preset_name: &str,
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        model: &str,
    ) -> IonResult<String> {
        let preset_name = single_line(preset_name, "preset name")?;
        let mut exec = vec![exec_program(program)?];
        for arg in args {
            exec.push(systemd_quote(arg)?);
        }
        let wait_secs = FILE_WAIT_SECS.to_string();
        let mut wait = vec![exec_program("/bin/sh")?];
        for arg in [
            "-c",
            WAIT_SCRIPT,
            "ion-llm-wait",
            wait_secs.as_str(),
            program,
            model,
        ] {
            wait.push(systemd_quote(arg)?);
        }
        let mut env_lines = String::new();
        for (key, value) in envs {
            let assignment = systemd_env_quote(&format!("{key}={value}"))?;
            env_lines.push_str(&format!("Environment={assignment}\n"));
        }
        Ok(format!(
            "# ion-llm-preset: {preset_name}\n\
             [Unit]\n\
             Description=Ion inference server\n\
             StartLimitIntervalSec={START_LIMIT_INTERVAL_SECS}\n\
             StartLimitBurst={START_LIMIT_BURST}\n\
             \n\
             [Service]\n\
             Type=simple\n\
             {env_lines}\
             ExecStartPre={wait}\n\
             TimeoutStartSec={START_TIMEOUT_SECS}\n\
             ExecStart={exec}\n\
             Restart=on-failure\n\
             RestartSec={RESTART_SECS}\n\
             \n\
             [Install]\n\
             WantedBy=default.target\n",
            wait = wait.join(" "),
            exec = exec.join(" "),
        ))
    }

    /// The ExecStart program word (argv[0]). systemd expands only
    /// %-specifiers in it, never $VARS, and refuses quotes, backslashes and
    /// control characters there however they are escaped (from v261 also
    /// * ? [). Whitespace is refused as well, so the word is never quoted and
    ///   `%` → `%%` is its only escape.
    pub fn exec_program(path: &str) -> IonResult<String> {
        let refused = path.chars().find_map(|c| match c {
            '"' | '\'' => Some("quotes"),
            '\\' => Some("backslashes"),
            '*' | '?' | '[' => Some("the glob characters * ? ["),
            c if c.is_control() => Some("control characters"),
            c if c.is_whitespace() => Some("whitespace"),
            _ => None,
        });
        if let Some(what) = refused {
            return Err(IonError::validation(format!(
                "Auto-start cannot use {path:?} as the program of a systemd unit: it contains \
                 {what}. Move llama-server to a path without quotes, backslashes, control \
                 characters, whitespace or * ? [, and set that path in Settings."
            )));
        }
        if !path.starts_with('/') {
            return Err(IonError::validation(format!(
                "Auto-start needs an absolute llama-server path. Replace {path:?} with the full path in Settings."
            )));
        }
        Ok(path.replace('%', "%%"))
    }

    /// Quote one ExecStart argument (argv[1..]): double quotes, backslash
    /// and quote escaped, `%` doubled against specifier expansion and `$`
    /// doubled against variable expansion.
    pub fn systemd_quote(s: &str) -> IonResult<String> {
        let s = single_line(s, "llama-server argument")?;
        Ok(format!("\"{}\"", escape(s).replace('$', "$$")))
    }

    /// Quote one Environment= assignment like an argument but leave `$`
    /// alone: there "the "$" character has no special meaning" (systemd.exec(5)).
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    pub fn systemd_env_quote(s: &str) -> IonResult<String> {
        let s = single_line(s, "environment variable")?;
        Ok(format!("\"{}\"", escape(s)))
    }

    /// Backslash and double quote escaped, `%` doubled.
    fn escape(s: &str) -> String {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
    }

    /// systemd ends a unit-file line at a line break and also at a NUL byte,
    /// so one inside a value would start a directive of its own: refuse it.
    fn single_line<'a>(s: &'a str, what: &str) -> IonResult<&'a str> {
        if s.contains(['\n', '\r', '\0']) {
            return Err(IonError::validation(format!(
                "Auto-start cannot write this {what} into a systemd unit, because it contains \
                 a line break or a NUL byte. Remove the character and try again."
            )));
        }
        Ok(s)
    }

    /// `systemctl show -p Id,…` output for one or more units: a block of
    /// Key=value lines per unit, blocks separated by blank lines. Keyed by Id.
    pub fn parse_show(text: &str) -> BTreeMap<String, UnitState> {
        let mut units = BTreeMap::new();
        for block in text.split("\n\n") {
            let mut id = None;
            let mut state = UnitState::default();
            for line in block.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                let value = value.trim().to_string();
                match key.trim() {
                    "Id" => id = Some(value),
                    "LoadState" => state.load_state = value,
                    "ActiveState" => state.active_state = value,
                    "SubState" => state.sub_state = value,
                    "Result" => state.result = value,
                    "UnitFileState" => state.unit_file_state = value,
                    "ExecMainPID" => state.main_started = !matches!(value.as_str(), "" | "0"),
                    _ => {}
                }
            }
            if let Some(id) = id {
                units.insert(id, state);
            }
        }
        units
    }

    /// Why the Linux-AMD TUI's unit conflicts with ion's, if it does: it
    /// starts its own llama-server, on port 8080 by default.
    pub fn tui_conflict(tui: &UnitState) -> Option<String> {
        let state = match (tui.enabled(), tui.running()) {
            (true, true) => "enabled and running",
            (true, false) => "enabled",
            (false, true) => "running",
            (false, false) => return None,
        };
        Some(format!(
            "The Linux-AMD TUI's llama-server.service is {state}. It runs its own llama-server, \
             on port 8080 by default, so with both units the two servers fight over the port \
             and the GPU memory. Keep one; to turn the TUI's off: systemctl --user disable \
             --now llama-server.service"
        ))
    }
}

// ------------------------------------------------------------------------
// Windows: per-user Task Scheduler launcher
// ------------------------------------------------------------------------

#[cfg(windows)]
pub(crate) async fn autostart_status(root: &DataRoot) -> IonResult<AutostartStatus> {
    crate::task::windows::status(root).await
}

#[cfg(windows)]
async fn install_autostart_impl(
    state: &AppState,
    _confirm_conflict: bool,
) -> IonResult<AutostartInstall> {
    crate::task::windows::install(state).await
}

#[cfg(windows)]
pub(crate) async fn uninstall_autostart_impl(root: &DataRoot) -> IonResult<AutostartStatus> {
    crate::task::windows::uninstall(root).await
}

#[cfg(windows)]
pub(crate) async fn rebind_autostart_impl(
    state: &AppState,
    preset: &presets::Preset,
) -> IonResult<bool> {
    crate::task::windows::rebind(state, preset).await
}

#[cfg(windows)]
pub(crate) async fn stop_autostart_impl(root: &DataRoot) -> IonResult<()> {
    crate::task::windows::stop(root).await
}

// Other platforms: not supported.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) async fn autostart_status(_root: &DataRoot) -> IonResult<AutostartStatus> {
    Ok(AutostartStatus {
        kind: "unsupported".into(),
        installed: false,
        path: String::new(),
        label: String::new(),
        loaded: false,
        task_running: None,
        bound_preset_name: None,
        bound_preset_id: None,
        unit: None,
        conflict: None,
        file_wait_secs: None,
        recovery: false,
        failed_exit_code: None,
        problem: None,
        unconfirmed_options: Vec::new(),
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
async fn install_autostart_impl(
    _state: &AppState,
    _confirm_conflict: bool,
) -> IonResult<AutostartInstall> {
    Err(IonError::validation(
        "Auto-start is not supported on this platform. Start the server from Home.".into(),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) async fn uninstall_autostart_impl(root: &DataRoot) -> IonResult<AutostartStatus> {
    autostart_status(root).await
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) async fn rebind_autostart_impl(
    _state: &AppState,
    _preset: &presets::Preset,
) -> IonResult<bool> {
    Err(IonError::validation(
        "Auto-start is not supported on this platform. Start the server from Home.".into(),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) async fn stop_autostart_impl(_root: &DataRoot) -> IonResult<()> {
    Err(IonError::validation(
        "Auto-start is not supported on this platform. Stop the server from Home.".into(),
    ))
}

/// Finding the auto-start job's listener: /proc/net/tcp and `launchctl list`
/// parsing. Free of I/O, so it is tested on every platform.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) mod serving {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    /// TCP state LISTEN in /proc/net/tcp.
    const LISTEN: &str = "0A";

    /// Inodes of the sockets listening at `peer` in a /proc/net/tcp or tcp6
    /// table: "sl local_address rem_address st … uid timeout inode …".
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn listen_inodes(table: &str, peer: SocketAddr) -> Vec<u64> {
        table
            .lines()
            .skip(1)
            .filter_map(|line| {
                let fields: Vec<&str> = line.split_whitespace().collect();
                let bound = proc_address(fields.get(1)?)?;
                if *fields.get(3)? != LISTEN || !listener_matches(bound, peer) {
                    return None;
                }
                fields.get(9)?.parse().ok()
            })
            .collect()
    }

    /// /proc prints each address word as a native-endian u32, and the port
    /// as a hexadecimal number. Reject malformed rows instead of guessing.
    fn proc_address(value: &str) -> Option<SocketAddr> {
        let (address, port) = value.rsplit_once(':')?;
        let port = u16::from_str_radix(port, 16).ok()?;
        let ip = match address.len() {
            8 => IpAddr::V4(Ipv4Addr::from(
                u32::from_str_radix(address, 16).ok()?.to_ne_bytes(),
            )),
            32 if address.is_ascii() => {
                let mut bytes = [0u8; 16];
                for (word, chunk) in address
                    .as_bytes()
                    .chunks_exact(8)
                    .zip(bytes.chunks_exact_mut(4))
                {
                    let word = std::str::from_utf8(word).ok()?;
                    chunk.copy_from_slice(&u32::from_str_radix(word, 16).ok()?.to_ne_bytes());
                }
                IpAddr::V6(Ipv6Addr::from(bytes))
            }
            _ => return None,
        };
        Some(SocketAddr::new(ip, port))
    }

    /// An exact bind or a wildcard of the same family accepts this peer.
    /// Do not assume an IPv6 wildcard accepts IPv4: IPV6_V6ONLY varies.
    fn listener_matches(bound: SocketAddr, peer: SocketAddr) -> bool {
        bound.port() == peer.port()
            && (bound.ip() == peer.ip()
                || (bound.is_ipv4() == peer.is_ipv4() && bound.ip().is_unspecified()))
    }

    /// `lsof -nP -a -p PID -i4TCP:PORT/-i6TCP:PORT -sTCP:LISTEN -Fn`.
    /// The query constrains the family, so its `*:port` is unambiguous.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    pub fn lsof_listens_on(output: &str, peer: SocketAddr) -> bool {
        output
            .lines()
            .filter_map(|line| line.strip_prefix('n'))
            .any(|name| {
                let bound = if let Some(port) = name.strip_prefix("*:") {
                    let Ok(port) = port.parse::<u16>() else {
                        return false;
                    };
                    let wildcard = if peer.is_ipv4() {
                        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
                    } else {
                        IpAddr::V6(Ipv6Addr::UNSPECIFIED)
                    };
                    SocketAddr::new(wildcard, port)
                } else {
                    let Ok(bound) = name.parse::<SocketAddr>() else {
                        return false;
                    };
                    bound
                };
                listener_matches(bound, peer)
            })
    }

    /// The inode in an fd link such as "socket:[12345]".
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn socket_inode(link: &str) -> Option<u64> {
        link.strip_prefix("socket:[")?
            .strip_suffix(']')?
            .parse()
            .ok()
    }

    /// Whether a /proc/PID/cgroup text places the process in `unit`. Only the
    /// cgroup v2 ("0::") line counts, and its last path component must be the
    /// unit itself, so a scope or service merely named alike does not match.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn cgroup_in_unit(text: &str, unit: &str) -> bool {
        text.lines()
            .filter_map(|line| line.strip_prefix("0::"))
            .any(|path| path.trim_end().rsplit('/').next() == Some(unit))
    }

    /// The `"PID" = 1234;` line of `launchctl list <label>`; absent while the
    /// job is loaded but not running.
    #[cfg_attr(not(test), allow(dead_code))] // No caller outside the tests.
    pub fn launchctl_pid(text: &str) -> Option<u32> {
        text.lines().find_map(|line| {
            line.trim()
                .strip_prefix("\"PID\" = ")?
                .trim_end_matches(';')
                .trim()
                .parse()
                .ok()
        })
    }
}

#[cfg(test)]
mod tests {
    /// The auto-start status names what the bound setup still needs confirmed.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_status_names_the_bound_setups_unconfirmed_options() {
        let (_dir, root) = crate::paths::root_tests::temp_root("status-options");
        let store = |answer: serde_json::Value| {
            let store = serde_json::json!({ "default_id": null, "presets": [{
                "id": "a", "name": "A", "model_path": "x", "host": "127.0.0.1", "port": 8080,
                "created_at": 0, "extra_args": "--tools get_datetime", "options_confirmed": answer,
            }]});
            std::fs::create_dir_all(root.config_dir().unwrap()).unwrap();
            let path = root.config_dir().unwrap().join("presets.json");
            std::fs::write(path, store.to_string()).unwrap();
        };
        store(serde_json::Value::Null);
        assert_eq!(super::unconfirmed_options(&root, "a"), ["--tools"]);
        assert!(super::unconfirmed_options(&root, "gone").is_empty());
        store(serde_json::json!({
            "confirmed_at": "2026-01-02T03:04:05Z", "host": "127.0.0.1",
            "grants": ["--tools=get_datetime", "--tools-runtime="],
        }));
        assert!(super::unconfirmed_options(&root, "a").is_empty());
    }

    /// An option that the setup switches off again needs no answer, and the
    /// note beside Settings' own text reads it the same way.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn the_status_names_no_option_that_the_setup_switches_off() {
        let (dir, root) = crate::paths::root_tests::temp_root("status-off");
        let engine = crate::engine::llamacpp::plant_b12110(dir.path());
        let config_dir = root.config_dir().unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        let store = serde_json::json!({ "default_id": null, "presets": [{
            "id": "a", "name": "A", "model_path": "x", "host": "127.0.0.1", "port": 8080,
            "created_at": 0, "extra_args": "--metrics --no-agent",
        }]});
        std::fs::write(config_dir.join("presets.json"), store.to_string()).unwrap();
        let settings = serde_json::json!({ "llama_server_path": engine, "extra_args": "--agent" });
        std::fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
        assert!(super::unconfirmed_options(&root, "a").is_empty());
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        for (text, allows) in [
            ("--agent --metrics", &["--agent"][..]),
            ("--agent --metrics --no-agent", &[]),
        ] {
            let check = super::check_extra_args(state.clone(), text.into()).await;
            let check = check.unwrap();
            assert_eq!(
                (check.problem, &*check.allows),
                (
                    None,
                    &*allows.iter().map(|a| a.to_string()).collect::<Vec<_>>()
                )
            );
        }
    }

    #[test]
    fn a_refused_install_carries_its_decision() {
        let autostart = super::AutostartStatus {
            kind: "systemd".into(),
            installed: false,
            path: String::new(),
            label: String::new(),
            loaded: false,
            task_running: None,
            bound_preset_name: None,
            bound_preset_id: None,
            unit: None,
            conflict: None,
            file_wait_secs: None,
            recovery: false,
            failed_exit_code: None,
            problem: None,
            unconfirmed_options: Vec::new(),
        };
        let v = serde_json::to_value(super::refused_install(
            crate::launch_policy::Decision::refuse("No."),
            Ok(autostart),
        ))
        .unwrap();
        assert_eq!(
            (v["status"].as_str(), v["autostart"]["kind"].as_str()),
            (Some("refused"), Some("systemd"))
        );
        assert_eq!(
            v["decision"],
            serde_json::to_value(crate::launch_policy::Decision::refuse("No.")).unwrap()
        );
        let failed = serde_json::to_value(super::refused_install(
            crate::launch_policy::Decision::refuse("No."),
            Err(crate::IonError::internal("private diagnostic".into())),
        ))
        .unwrap();
        assert_eq!(failed["status"], "refused");
        assert_eq!(failed["decision"], v["decision"]);
        assert!(failed["autostart"].is_null());
        assert!(failed["status_error"]
            .as_str()
            .unwrap()
            .contains("no job was changed"));
        assert!(!failed.to_string().contains("private diagnostic"));
    }

    #[test]
    fn platform_defaults_preserve_saved_values() {
        let defaults = super::Settings::default();
        assert_eq!(defaults.default_host, "127.0.0.1");
        assert_eq!(defaults.default_port, 8080);
        if cfg!(windows) {
            assert_eq!(defaults.ctx_size, Some(16384));
            assert_eq!(defaults.n_gpu_layers, None);
        } else {
            assert_eq!(defaults.ctx_size, Some(32768));
            assert_eq!(defaults.n_gpu_layers, Some(999));
        }
        let saved: super::Settings =
            serde_json::from_str(r#"{"ctx_size":32768,"n_gpu_layers":999}"#).unwrap();
        assert_eq!(saved.ctx_size, Some(32768));
        assert_eq!(saved.n_gpu_layers, Some(999));

        // Only this platform's launch defaults can be ion defaults, and a
        // saved value counts only while it equals the shipped one.
        let fields: Vec<&str> = super::ion_default_fields().to_vec();
        assert_eq!(
            fields,
            if cfg!(windows) {
                vec!["ctx_size"]
            } else {
                vec!["ctx_size", "n_gpu_layers"]
            }
        );
        assert_eq!(
            marks("{}").keys().map(String::as_str).collect::<Vec<_>>(),
            fields
        );
        let marked: Vec<String> = marks(r#"{"ctx_size":32768,"n_gpu_layers":999}"#)
            .into_keys()
            .collect();
        assert_eq!(
            marked,
            if cfg!(windows) {
                Vec::<String>::new()
            } else {
                vec!["ctx_size".to_string(), "n_gpu_layers".to_string()]
            }
        );
        // With a record, the record decides: an empty one marks no stored value.
        let recorded = r#"{"ctx_size":32768,"n_gpu_layers":999,"ion_defaults":{}}"#;
        assert!(marks(recorded).is_empty());
        let recorded: super::Settings = serde_json::from_str(recorded).unwrap();
        assert_eq!(
            (recorded.ctx_size, recorded.n_gpu_layers),
            (Some(32768), Some(999))
        );
        // The record is no Settings field: a Save never writes it from the struct.
        assert!(serde_json::to_value(&recorded)
            .unwrap()
            .get("ion_defaults")
            .is_none());
    }

    fn marks(text: &str) -> super::Marks {
        super::Previous::read(Some(text)).unwrap().marks()
    }

    fn marks_of(bytes: &[u8]) -> super::Marks {
        marks(std::str::from_utf8(bytes).unwrap())
    }

    struct Dir(std::path::PathBuf);
    impl Dir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "ion-llm-settings-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn file(&self) -> std::path::PathBuf {
            self.0.join("settings.json")
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn fr11_settings_save_archives_corruption_and_reloads_the_configured_engine() {
        let _storage = crate::paths::storage_mutex().lock().unwrap();
        let dir = Dir::new();
        let path = dir.file();
        let corrupt = b"{\"default_port\": \"not a port\"}";
        let configured = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: Some(dir.0.join("engine").to_string_lossy().into_owned()),
            presets_path: String::new(),
            settings_path: path.to_string_lossy().into_owned(),
        };
        let mut settings = super::Settings {
            llama_server_path: configured.llama_server_path.clone(),
            ..super::Settings::default()
        };
        std::fs::write(&path, corrupt).unwrap();
        super::save_settings_at(
            &mut Default::default(),
            &path,
            Some(&configured),
            &settings,
            &[],
        )
        .unwrap();

        let archive = crate::paths::recovery::archives_at(&path)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(std::fs::read(&archive).unwrap(), corrupt);
        let reloaded = super::load_settings_at(&path, Some(&configured)).unwrap();
        assert_eq!(reloaded.default_port, settings.default_port);
        assert_eq!(reloaded.llama_server_path, configured.llama_server_path);
        assert!(
            super::parse_settings(Some(&std::fs::read_to_string(&path).unwrap()))
                .unwrap()
                .llama_server_path
                .is_none()
        );
        assert_eq!(
            super::ion_defaults_at(&path, true).unwrap().fields,
            super::shipped_values()
        );

        settings.default_port = 8123;
        super::save_settings_at(
            &mut Default::default(),
            &path,
            Some(&configured),
            &settings,
            &[],
        )
        .unwrap();
        assert_eq!(
            super::load_settings_at(&path, Some(&configured))
                .unwrap()
                .default_port,
            8123
        );
        assert_eq!(
            crate::paths::recovery::archives_at(&path).unwrap(),
            vec![archive.clone()]
        );
        assert_eq!(std::fs::read(&archive).unwrap(), corrupt);
    }

    #[test]
    fn fr11_desktop_settings_read_recovers_and_keeps_missing_custom_store_strict() {
        let dir = Dir::new();
        let path = dir.file();
        let corrupt = b"{\"default_port\":";
        std::fs::write(&path, corrupt).unwrap();
        let prepare = || {
            let _storage = crate::paths::storage_mutex().lock().unwrap();
            super::prepare_desktop_settings_at(&mut Default::default(), &path, true)
        };
        prepare().unwrap();
        let defaults = super::Settings::default();
        let expected = super::saved_document(None, &defaults, &[]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        assert_eq!(
            super::load_settings_at(&path, None).unwrap().default_port,
            defaults.default_port
        );
        let archives = crate::paths::recovery::archives_at(&path).unwrap();
        assert_eq!(archives.len(), 1);
        assert_eq!(std::fs::read(&archives[0]).unwrap(), corrupt);

        std::fs::remove_file(&path).unwrap();
        assert!(prepare().is_err());
        assert!(!path.exists());
        std::fs::create_dir(&path).unwrap();
        assert!(prepare().is_err());
        assert!(path.is_dir());
        assert_eq!(
            crate::paths::recovery::archives_at(&path).unwrap(),
            archives
        );
        assert_eq!(std::fs::read(&archives[0]).unwrap(), corrupt);
    }

    #[test]
    fn fr11_settings_marker_actions_distinguish_invalid_utf8_whitespace_and_missing() {
        let _storage = crate::paths::storage_mutex().lock().unwrap();
        for (corrupt, configured) in [(&b"\xff \t"[..], false), (&b" \t\r\n"[..], true)] {
            let dir = Dir::new();
            let path = dir.file();
            std::fs::write(&path, corrupt).unwrap();
            let defaults = super::rewrite_markers_at(
                &mut Default::default(),
                &path,
                configured,
                super::dismissed_document,
            )
            .unwrap();
            assert_eq!(defaults.fields, super::shipped_values());
            assert!(!defaults.notice);
            let archives = crate::paths::recovery::archives_at(&path).unwrap();
            assert_eq!(archives.len(), 1);
            assert_eq!(std::fs::read(&archives[0]).unwrap(), corrupt);
        }

        let dir = Dir::new();
        let path = dir.file();
        assert!(super::rewrite_markers_at(
            &mut Default::default(),
            &path,
            true,
            super::dismissed_document
        )
        .is_err());
        assert!(dir.names().is_empty());
        std::fs::write(&path, b" \t\r\n").unwrap();
        let defaults = super::rewrite_markers_at(
            &mut Default::default(),
            &path,
            false,
            super::dismissed_document,
        )
        .unwrap();
        assert_eq!(defaults.fields, super::shipped_values());
        assert_eq!(dir.names(), vec!["settings.json"]);
        assert_eq!(std::fs::read(&path).unwrap(), b" \t\r\n");
    }

    #[test]
    fn fr11_settings_strict_readers_and_forget_leave_corruption_intact() {
        let dir = Dir::new();
        let path = dir.file();
        let configured = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: None,
            presets_path: String::new(),
            settings_path: path.to_string_lossy().into_owned(),
        };
        for corrupt in [
            &b"{\"llama_server_path\": \"engine\",broken"[..],
            &b"\xff"[..],
        ] {
            std::fs::write(&path, corrupt).unwrap();
            assert!(super::load_settings_at(&path, Some(&configured)).is_err());
            assert!(super::unused_engine_path_at(&path, Some(&configured)).is_err());
            assert!(
                super::forget_unused_engine_path_at(&path, Some(&configured), "engine").is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), corrupt);
            assert_eq!(dir.names(), vec!["settings.json"]);
        }
    }

    #[test]
    fn fr10_store_unknown_settings_default() {
        let error = super::kept_document(None, "no_such_field").unwrap_err();
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "validation.failed");
        assert_eq!(payload["error"]["retryable"], false);
    }

    #[test]
    fn fr10_store_stale_engine_path() {
        let dir = Dir::new();
        let path = dir.file();
        let before = br#"{"default_port":8123,"future":true}"#;
        std::fs::write(&path, before).unwrap();
        let attempted = super::Settings {
            llama_server_path: Some("stale-engine-path".into()),
            ..Default::default()
        };
        let error = super::save_settings_at(&mut Default::default(), &path, None, &attempted, &[])
            .unwrap_err();
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "conflict");
        assert_eq!(payload["error"]["retryable"], true);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    fn shipped(field: &str) -> serde_json::Value {
        super::Settings::default().field_value(field).unwrap()
    }

    fn parsed(bytes: &[u8]) -> serde_json::Map<String, serde_json::Value> {
        serde_json::from_slice::<serde_json::Value>(bytes)
            .unwrap()
            .as_object()
            .unwrap()
            .clone()
    }

    /// Asserts `after` keeps every key of `before` at the same parsed value
    /// and adds only the two marker keys; returns the record it added.
    fn only_markers_added(before: &str, after: &[u8]) -> (serde_json::Value, bool) {
        let before = parsed(before.as_bytes());
        let mut after = parsed(after);
        let record = after.remove("ion_defaults").expect("record added");
        let notice = after
            .remove("defaults_notice")
            .and_then(|v| v.as_bool())
            .expect("notice flag added");
        assert_eq!(
            after, before,
            "no pre-existing key changes and nothing else is added"
        );
        (record, notice)
    }

    #[test]
    fn the_one_time_record_marks_only_values_equal_to_this_platforms_shipped_defaults() {
        let ctx = shipped("ctx_size");
        let other_ctx = if cfg!(windows) {
            serde_json::json!(32768)
        } else {
            serde_json::json!(16384)
        };
        // Each shape, with the fields it records on Windows and elsewhere.
        let rows: Vec<(String, Vec<&str>, Vec<&str>)> = vec![
            ("{}".into(), vec!["ctx_size"], vec!["ctx_size", "n_gpu_layers"]),
            (r#"{"ctx_size":null}"#.into(), vec![], vec!["n_gpu_layers"]),
            (format!(r#"{{"ctx_size":{ctx}}}"#), vec!["ctx_size"], vec!["ctx_size", "n_gpu_layers"]),
            (format!(r#"{{"ctx_size":{other_ctx}}}"#), vec![], vec!["n_gpu_layers"]),
            (r#"{"ctx_size":12345,"n_gpu_layers":null}"#.into(), vec![], vec![]),
            (r#"{"ctx_size":12345,"n_gpu_layers":999}"#.into(), vec![], vec!["n_gpu_layers"]),
            (r#"{"ctx_size":12345,"n_gpu_layers":12}"#.into(), vec![], vec![]),
            (r#"{"threads":4,"extra_args":"--example","recommended_flags":false}"#.into(), vec!["ctx_size"], vec!["ctx_size", "n_gpu_layers"]),
            (r#"{"future_option":{"enabled":true},"extensions":{"example.policy":{"v":1}}}"#.into(), vec!["ctx_size"], vec!["ctx_size", "n_gpu_layers"]),
            // Written before recommended_flags existed: every launch key, nulls included.
            (r#"{"default_host":"127.0.0.1","default_port":8080,"llama_server_path":null,"ctx_size":32768,"n_gpu_layers":999,"threads":null,"extra_args":null}"#.into(),
                vec![], vec!["ctx_size", "n_gpu_layers"]),
            // Written before the launch fields existed: host and port only.
            (r#"{"default_host":"127.0.0.1","default_port":8123}"#.into(), vec!["ctx_size"], vec!["ctx_size", "n_gpu_layers"]),
            // A notice flag without a record does not stop the record.
            (r#"{"defaults_notice":false}"#.into(), vec!["ctx_size"], vec!["ctx_size", "n_gpu_layers"]),
        ];
        for (before, windows, others) in rows {
            let expected = if cfg!(windows) { windows } else { others };
            let after =
                super::migrated_document(&before).unwrap_or_else(|| panic!("{before} is recorded"));
            let mut before_keys = parsed(before.as_bytes());
            before_keys.remove("defaults_notice");
            let (record, notice) =
                only_markers_added(&serde_json::Value::Object(before_keys).to_string(), &after);
            let record = record.as_object().unwrap().clone();
            assert_eq!(
                record.keys().map(String::as_str).collect::<Vec<_>>(),
                expected,
                "{before}"
            );
            for (field, value) in &record {
                assert_eq!(
                    value,
                    &shipped(field),
                    "{before}: {field} records the shipped value"
                );
            }
            assert_eq!(notice, !expected.is_empty(), "{before}");
            // The record changes no value any reader sees, and reads back as recorded.
            let old: super::Settings = serde_json::from_str(&before).unwrap();
            let new: super::Settings = serde_json::from_slice(&after).unwrap();
            assert_eq!(
                serde_json::to_value(&old).unwrap(),
                serde_json::to_value(&new).unwrap(),
                "{before}"
            );
            assert_eq!(
                marks(&before),
                marks_of(&after),
                "{before}: in memory = recorded"
            );
            // An absent key stays absent.
            for field in super::ion_default_fields() {
                assert_eq!(
                    parsed(before.as_bytes()).contains_key(*field),
                    parsed(&after).contains_key(*field)
                );
            }
            assert!(
                super::migrated_document(std::str::from_utf8(&after).unwrap()).is_none(),
                "{before}: once only"
            );
        }
        // Nothing is written for a blank file, one that does not load, or one already recorded.
        for unchanged in [
            "",
            "  \n",
            "[]",
            "broken json",
            r#"{"extensions":null}"#,
            r#"{"extensions":[]}"#,
            r#"{"extensions":"x"}"#,
            r#"{"extensions":42}"#,
            r#"{"ctx_size":"16384"}"#,
            r#"{"ctx_size":16384.0}"#,
            r#"{"ctx_size":-1}"#,
            r#"{"ctx_size":1,"ctx_size":2}"#,
            r#"{"ion_defaults":{}}"#,
            r#"{"ion_defaults":null}"#,
            r#"{"ion_defaults":{},"ion_defaults":{}}"#,
        ] {
            assert!(
                super::migrated_document(unchanged).is_none(),
                "{unchanged:?} is not written"
            );
        }
    }

    #[test]
    fn the_one_time_record_leaves_other_keys_as_written() {
        // Key order, duplicate keys and number text a parse-and-reserialize would change.
        let before = "{\"zeta\": 1e3, \"future_option\": 18446744073709551616, \"alpha\": [1, 2.50],\n\
                      \"dup\": 1, \"dup\": 2, \"nested\": {\"b\": 1, \"a\": 2}, \"default_port\": 8123}";
        let after = String::from_utf8(super::migrated_document(before).unwrap()).unwrap();
        let entries = [
            r#""zeta": 1e3"#,
            r#""future_option": 18446744073709551616"#,
            r#""alpha": [1, 2.50]"#,
            r#""dup": 1"#,
            r#""dup": 2"#,
            r#""nested": {"b": 1, "a": 2}"#,
            r#""default_port": 8123"#,
            r#""ion_defaults": "#,
            r#""defaults_notice": true"#,
        ];
        let mut at = 0;
        for entry in entries {
            let found = after[at..]
                .find(entry)
                .unwrap_or_else(|| panic!("{entry} follows in order in {after}"));
            at += found + entry.len();
        }
        // Marker writes after it keep that text too.
        let dismissed =
            String::from_utf8(super::dismissed_document(Some(&after)).unwrap().unwrap()).unwrap();
        assert_eq!(
            dismissed,
            after.replace(r#""defaults_notice": true"#, r#""defaults_notice": false"#)
        );
        let kept = String::from_utf8(
            super::kept_document(Some(&dismissed), "ctx_size")
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert!(
            kept.starts_with("{\n  \"zeta\": 1e3,\n  \"future_option\": 18446744073709551616,"),
            "{kept}"
        );
        assert!(
            kept.contains(&format!("\"ctx_size\": {}", shipped("ctx_size"))),
            "{kept}"
        );
    }

    #[test]
    fn a_recorded_field_stays_an_ion_default_only_while_its_value_equals_the_record() {
        let ctx = shipped("ctx_size");
        // n_gpu_layers is stored as null throughout: an absent key would be an ion default.
        let marked = |json: String| -> Vec<String> { marks(&json).into_keys().collect() };
        assert_eq!(
            marked(format!(
                r#"{{"ctx_size":{ctx},"n_gpu_layers":null,"ion_defaults":{{"ctx_size":{ctx}}}}}"#
            )),
            vec!["ctx_size"]
        );
        // A hand edit or an older build's save makes the field the user's.
        assert!(marked(format!(
            r#"{{"ctx_size":12345,"n_gpu_layers":null,"ion_defaults":{{"ctx_size":{ctx}}}}}"#
        ))
        .is_empty());
        // A record no longer naming the field leaves it the user's, also at the shipped value.
        assert!(marked(format!(
            r#"{{"ctx_size":{ctx},"n_gpu_layers":null,"ion_defaults":{{}}}}"#
        ))
        .is_empty());
        // A malformed record marks nothing stored; it does not stop the load.
        for record in ["null", "[]", "\"x\"", "7"] {
            assert!(
                marked(format!(
                    r#"{{"ctx_size":{ctx},"n_gpu_layers":12,"ion_defaults":{record}}}"#
                ))
                .is_empty(),
                "{record}"
            );
        }
        // Fields outside this platform's set are never ion defaults.
        assert!(marked(r#"{"ctx_size":null,"n_gpu_layers":null,"threads":4,"ion_defaults":{"threads":4,"recommended_flags":true}}"#.into()).is_empty());
    }

    #[test]
    fn an_absent_key_is_an_ion_default_whatever_the_record_says() {
        // The key takes the shipped value, which another platform or a later
        // build may ship differently than the value recorded for it.
        for record in [r#"{"ctx_size":12345}"#, "{}", "null"] {
            let text = format!(r#"{{"default_port":8123,"ion_defaults":{record}}}"#);
            let marked = marks(&text);
            assert_eq!(
                marked.get("ctx_size"),
                Some(&shipped("ctx_size")),
                "{record}"
            );
            let loaded: super::Settings = serde_json::from_str(&text).unwrap();
            assert_eq!(loaded.field_value("ctx_size"), Some(shipped("ctx_size")));
            // Use ion default writes it out with its record; Keep makes it the user's.
            let restored = super::restored_document(Some(&text), "ctx_size")
                .unwrap()
                .expect("pinned with its record");
            assert_eq!(
                marks_of(&restored).get("ctx_size"),
                Some(&shipped("ctx_size"))
            );
            assert_eq!(
                parsed(&restored)["ion_defaults"]["ctx_size"],
                shipped("ctx_size")
            );
            let kept = super::kept_document(Some(&text), "ctx_size")
                .unwrap()
                .unwrap();
            assert_eq!(parsed(&kept)["ctx_size"], shipped("ctx_size"));
            assert!(!marks_of(&kept).contains_key("ctx_size"));
        }
        // With the shipped value recorded, Use ion default has nothing to do.
        let current = format!(
            r#"{{"ion_defaults":{{"ctx_size":{}}}}}"#,
            shipped("ctx_size")
        );
        assert!(super::restored_document(Some(&current), "ctx_size")
            .unwrap()
            .is_none());
    }

    #[test]
    fn marker_writes_keep_record_entries_this_platform_does_not_use() {
        // Fields from another platform or a later build stay in the record.
        let foreign: Vec<&str> = ["n_gpu_layers", "example_field"]
            .into_iter()
            .filter(|f| !super::ion_default_fields().contains(f))
            .collect();
        let ctx = shipped("ctx_size");
        let text = format!(
            r#"{{"ctx_size":{ctx},"n_gpu_layers":999,"ion_defaults":{{"ctx_size":{ctx},"n_gpu_layers":999,"example_field":7}},"defaults_notice":true}}"#
        );
        let loaded: super::Settings = serde_json::from_str(&text).unwrap();
        let writes: Vec<(&str, Vec<u8>)> = vec![
            (
                "save",
                super::saved_document(
                    Some(&text),
                    &super::Settings {
                        ctx_size: Some(12345),
                        ..loaded.clone()
                    },
                    &[],
                )
                .unwrap(),
            ),
            (
                "patch",
                super::saved_document(Some(&text), &loaded, &["ctx_size".into()]).unwrap(),
            ),
            (
                "keep",
                super::kept_document(Some(&text), "ctx_size")
                    .unwrap()
                    .unwrap(),
            ),
            (
                "dismiss",
                super::dismissed_document(Some(&text)).unwrap().unwrap(),
            ),
        ];
        for (write, bytes) in writes {
            let record = parsed(&bytes)["ion_defaults"].as_object().unwrap().clone();
            for field in &foreign {
                assert_eq!(
                    record.get(*field),
                    parsed(text.as_bytes())["ion_defaults"].get(*field),
                    "{write} keeps {field}"
                );
            }
            if write != "dismiss" {
                assert!(!record.contains_key("ctx_size"), "{write} drops ctx_size");
            }
        }
    }

    #[test]
    fn a_second_load_writes_nothing() {
        let dir = Dir::new();
        let before = r#"{"default_port":8123,"future_option":true}"#;
        std::fs::write(dir.file(), before).unwrap();
        assert!(super::record_ion_defaults_at(&dir.file()).unwrap());
        let first = std::fs::read(dir.file()).unwrap();
        only_markers_added(before, &first);
        let modified = std::fs::metadata(dir.file()).unwrap().modified().unwrap();
        assert!(!super::record_ion_defaults_at(&dir.file()).unwrap());
        assert_eq!(std::fs::read(dir.file()).unwrap(), first);
        assert_eq!(
            std::fs::metadata(dir.file()).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(
            dir.names(),
            vec!["settings.json"],
            "no temporary file is left"
        );
    }

    #[test]
    fn a_read_only_file_is_not_recorded_and_keeps_its_permissions() {
        let dir = Dir::new();
        let before = r#"{"default_port":8123}"#;
        std::fs::write(dir.file(), before).unwrap();
        let mut read_only = std::fs::metadata(dir.file()).unwrap().permissions();
        read_only.set_readonly(true);
        std::fs::set_permissions(dir.file(), read_only).unwrap();
        assert!(!super::record_ion_defaults_at(&dir.file()).unwrap());
        assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), before);
        assert!(std::fs::metadata(dir.file())
            .unwrap()
            .permissions()
            .readonly());
        let mut writable = std::fs::metadata(dir.file()).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
        std::fs::set_permissions(dir.file(), writable).unwrap();
        assert!(super::record_ion_defaults_at(&dir.file()).unwrap());
        assert!(!std::fs::metadata(dir.file())
            .unwrap()
            .permissions()
            .readonly());
    }

    #[test]
    fn a_missing_file_creates_nothing_and_reads_as_all_ion_defaults() {
        let dir = Dir::new();
        assert!(!super::record_ion_defaults_at(&dir.file()).unwrap());
        let state = super::ion_defaults_at(&dir.file(), false).unwrap();
        assert_eq!(
            super::Previous::read(None).unwrap().marks(),
            super::shipped_values()
        );
        assert_eq!(
            state,
            super::IonDefaults {
                fields: super::shipped_values(),
                shipped: super::shipped_values(),
                notice: false
            }
        );
        std::fs::write(dir.file(), " \n").unwrap();
        assert!(!super::record_ion_defaults_at(&dir.file()).unwrap());
        assert_eq!(std::fs::read(dir.file()).unwrap(), b" \n");
        std::fs::remove_file(dir.file()).unwrap();
        // Keep or dismiss with nothing to change writes nothing either.
        super::rewrite_markers_at(
            &mut Default::default(),
            &dir.file(),
            false,
            super::dismissed_document,
        )
        .unwrap();
        super::rewrite_markers_at(&mut Default::default(), &dir.file(), false, |t| {
            super::restored_document(t, "ctx_size")
        })
        .unwrap();
        assert!(dir.names().is_empty());
        // A configured file must exist; it is never created by a load.
        assert!(super::load_settings_at(
            &dir.file(),
            Some(&crate::paths::PathSettings {
                models_dir: String::new(),
                venv_path: None,
                llama_server_path: None,
                presets_path: String::new(),
                settings_path: dir.file().to_string_lossy().into_owned()
            })
        )
        .is_err());
        assert!(dir.names().is_empty());
    }

    #[test]
    fn the_launcher_path_never_writes_settings() {
        let dir = Dir::new();
        let before = r#"{"default_port":8123,"threads":4}"#;
        std::fs::write(dir.file(), before).unwrap();
        let modified = std::fs::metadata(dir.file()).unwrap().modified().unwrap();
        // The launcher reads through load_settings_at (get_settings_sync); the
        // ion-default answer is computed from the file without writing it.
        let settings = super::load_settings_at(&dir.file(), None).unwrap();
        assert_eq!(settings.default_port, 8123);
        assert_eq!(
            super::ion_defaults_at(&dir.file(), false).unwrap().fields,
            super::shipped_values()
        );
        assert_eq!(std::fs::read(dir.file()).unwrap(), before.as_bytes());
        assert_eq!(
            std::fs::metadata(dir.file()).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(dir.names(), vec!["settings.json"]);
        // The launcher reaches settings only through the read-only loader.
        let launcher = include_str!("../launcher.rs");
        assert!(launcher.contains("get_settings_sync"));
        for writer in [
            "record_ion_defaults",
            "migrated_document",
            "update_settings",
            "save_settings",
            "rewrite_markers",
            "keep_setting_value",
            "use_ion_default",
            "dismiss_defaults_notice",
            "get_ion_defaults",
            "atomic_write",
            "forget_unused_engine_path",
            "settings::get_settings()",
        ] {
            assert!(
                !launcher.contains(writer),
                "the launcher must not call {writer}"
            );
        }
    }

    #[test]
    fn a_save_drops_the_kept_sign_in_answer_and_a_refused_one_keeps_it() {
        use crate::commands::server::sign_in::{Proof, SignIn};
        fn kept_after<T>(
            update: crate::IonResult<T>,
            saved: impl FnOnce(&T) -> bool,
            answer: Option<Proof>,
        ) -> Option<Proof> {
            let sign_in = SignIn::System {
                root: crate::paths::root_tests::fixed(std::path::Path::new("ion-llm-test-unused")),
                proof: std::sync::Mutex::new(answer),
                asking: tokio::sync::Mutex::new(()),
            };
            let _ = super::forget_sign_in_after(update, saved, &sign_in);
            match &sign_in {
                SignIn::System { proof, .. } => *proof.lock().unwrap(),
                _ => unreachable!(),
            }
        }
        let answer = Some(Proof {
            pid: 40,
            birth: 7,
            sign_in: Some(false),
            asked: std::time::Instant::now(),
        });
        let dir = Dir::new();
        std::fs::write(dir.file(), r#"{"default_port":8123}"#).unwrap();
        let loaded = super::load_settings_at(&dir.file(), None).unwrap();
        let saved = super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                default_port: 9000,
                ..loaded.clone()
            },
            &[],
        );
        assert!(saved.is_ok());
        assert_eq!(
            kept_after(saved, |_| true, answer),
            None,
            "a Settings save drops the kept answer"
        );
        let refused = super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                llama_server_path: Some(r"D:\e\llama-server.exe".into()),
                ..loaded
            },
            &[],
        );
        assert!(refused.is_err(), "Settings refuse an engine path change");
        assert_eq!(
            kept_after(refused, |_| true, answer),
            answer,
            "a refused save keeps it"
        );
        let paths = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: Some(r"D:\e\llama-server.exe".into()),
            presets_path: String::new(),
            settings_path: String::new(),
        };
        let saved_paths =
            |update: &super::PathsUpdate| matches!(update, super::PathsUpdate::Saved { .. });
        assert_eq!(
            kept_after(
                Ok(super::PathsUpdate::Saved {
                    paths: paths.clone()
                }),
                saved_paths,
                answer
            ),
            None,
            "Save paths, which changes the engine path, drops it"
        );
        assert_eq!(
            kept_after(
                Ok(super::PathsUpdate::ConfirmMigration { paths }),
                saved_paths,
                answer
            ),
            answer,
            "a migration still to confirm saved nothing"
        );
        assert_eq!(
            kept_after::<super::PathsUpdate>(
                Err(crate::IonError::internal("no".into())),
                saved_paths,
                answer
            ),
            answer
        );
    }

    #[test]
    fn fr11_settings_save_keeps_unsent_raw_fields_and_marker_rules() {
        let dir = Dir::new();
        let path = dir.file();
        let number = "18446744073709551617";
        let raw_extension = format!(r#"{{"limit":{number}}}"#);
        let engine = serde_json::json!("legacy-engine");
        let ctx_size = super::Settings::default().ctx_size.unwrap();
        let before = format!(
            r#"{{"llama_server_path":{engine},"ctx_size":{ctx_size},"ion_defaults":{{"ctx_size":{ctx_size},"future_field":{number}}},"defaults_notice":true,"future":{number},"extensions":{{"future.policy":{raw_extension},"known.policy":{{"v":1}}}}}}"#,
        );
        std::fs::write(&path, before).unwrap();
        let configured = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: Some("configured-engine".into()),
            presets_path: String::new(),
            settings_path: path.to_string_lossy().into_owned(),
        };
        let mut incoming = super::load_settings_at(&path, Some(&configured)).unwrap();
        assert_eq!(incoming.llama_server_path, configured.llama_server_path);
        incoming.default_port = 9090;
        incoming.extensions.remove("future.policy");
        incoming
            .extensions
            .insert("known.policy".into(), serde_json::json!({"v":2}));

        super::save_settings_at(
            &mut Default::default(),
            &path,
            Some(&configured),
            &incoming,
            &[],
        )
        .unwrap();

        let saved = std::fs::read_to_string(&path).unwrap();
        let saved = super::RawDocument::parse(&saved).unwrap();
        let raw = |key: &str| {
            saved
                .0
                .iter()
                .find(|(name, _)| name == key)
                .unwrap()
                .1
                .get()
        };
        assert_eq!(raw("future"), number);
        let extensions = super::RawDocument::parse(raw("extensions")).unwrap();
        let unsent = extensions
            .0
            .iter()
            .find(|(name, _)| name == "future.policy")
            .unwrap();
        assert_eq!(unsent.1.get(), raw_extension);
        assert_eq!(
            extensions.value("known.policy"),
            Some(serde_json::json!({"v":2}))
        );
        assert_eq!(saved.value("default_port"), Some(serde_json::json!(9090)));
        assert_eq!(saved.value("llama_server_path"), Some(engine));
        assert_eq!(
            saved.value("defaults_notice"),
            Some(serde_json::json!(true))
        );
        let marks = saved.nested_object("ion_defaults").unwrap();
        assert_eq!(marks.value("ctx_size"), Some(serde_json::json!(ctx_size)));
        assert_eq!(marks.raw("future_field"), Some(number));
        assert!(crate::paths::recovery::archives_at(&path)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn fr11_sparse_settings_payload_keeps_unsent_extension_text_exactly() {
        let dir = Dir::new();
        let path = dir.file();
        let opaque =
            r#"{"limit":18446744073709551617,"ratio":0.1000000000000000055511151231257827}"#;
        std::fs::write(&path, format!(
            r#"{{"default_port":8123,"extensions":{{"opaque.a":{opaque},"edited.b":{{"old":true,"v":1}},"cleared.c":{{"v":1}}}}}}"#,
        )).unwrap();
        let loaded = super::load_settings_at(&path, None).unwrap();
        // Decoding rounds the opaque value, so the UI must not send it back.
        assert_ne!(
            serde_json::to_string(&loaded.extensions["opaque.a"]).unwrap(),
            opaque
        );
        let extensions = || {
            let text = std::fs::read_to_string(&path).unwrap();
            super::RawDocument::parse(&text)
                .unwrap()
                .nested_object("extensions")
                .unwrap()
        };
        let save = |sent: serde_json::Value, port: u16| {
            let payload = super::Settings {
                default_port: port,
                extensions: serde_json::from_value(sent).unwrap(),
                ..loaded.clone()
            };
            super::save_settings_at(&mut Default::default(), &path, None, &payload, &[]).unwrap();
        };

        // A port-only payload omits every ID: each keeps its exact text.
        save(serde_json::json!({}), 9090);
        let after = extensions();
        assert_eq!(after.raw("opaque.a"), Some(opaque));
        assert_eq!(after.raw("edited.b"), Some(r#"{"old":true,"v":1}"#));
        assert_eq!(
            super::load_settings_at(&path, None).unwrap().default_port,
            9090
        );

        // A submitted ID is replaced whole, never merged; an explicit null replaces too.
        save(
            serde_json::json!({"edited.b": {"v": 2}, "cleared.c": null}),
            9091,
        );
        let after = extensions();
        assert_eq!(after.raw("opaque.a"), Some(opaque));
        assert_eq!(after.value("edited.b"), Some(serde_json::json!({"v": 2})));
        assert_eq!(after.raw("cleared.c"), Some("null"));
        assert_eq!(
            super::load_settings_at(&path, None).unwrap().default_port,
            9091
        );
    }

    /// The save reply is what the file holds, so the page's comparison baseline
    /// follows it: unsent ids it kept, and none after a save recovered the file.
    #[test]
    fn fr11_settings_save_replies_with_the_stored_extensions() {
        let dir = Dir::new();
        let path = dir.file();
        std::fs::write(
            &path,
            r#"{"default_port":8123,"extensions":{"kept.a":{"v":1},"edited.b":{"v":1}}}"#,
        )
        .unwrap();
        let loaded = super::load_settings_at(&path, None).unwrap();
        let sparse = super::Settings {
            default_port: 9090,
            extensions: serde_json::from_value(serde_json::json!({"edited.b": {"v": 2}})).unwrap(),
            ..loaded.clone()
        };
        let reply =
            super::save_and_reload_at(&mut Default::default(), &path, None, &sparse, &[]).unwrap();
        assert_eq!(reply.default_port, 9090);
        assert_eq!(
            serde_json::to_value(&reply.extensions).unwrap(),
            serde_json::json!({"kept.a": {"v": 1}, "edited.b": {"v": 2}}),
        );

        // A save that recovers a corrupt file keeps only the ids it sent.
        std::fs::write(&path, b"{\"default_port\":").unwrap();
        let mut diagnostics = super::SettingsDiagnostics::default();
        let reply = super::save_and_reload_at(&mut diagnostics, &path, None, &sparse, &[]).unwrap();
        assert!(diagnostics.recovered);
        assert_eq!(
            serde_json::to_value(&reply.extensions).unwrap(),
            serde_json::json!({"edited.b": {"v": 2}}),
        );
    }

    #[cfg(unix)]
    #[test]
    fn fr11_settings_writes_keep_private_modes_under_permissive_umask() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        const MARKER: &str = "ION_TEST_SETTINGS_MODE_MARKER";
        let Some(marker) = std::env::var_os(MARKER) else {
            let dir = Dir::new();
            let marker = dir.0.join("child-done");
            crate::paths::bounded_child(
                "commands::settings::tests::fr11_settings_writes_keep_private_modes_under_permissive_umask",
                &[(MARKER, marker.as_os_str())],
                &marker,
            ).unwrap();
            return;
        };
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        let set = |path: &std::path::Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        // The test child runs only this fixture. Keep the parent's umask untouched.
        let previous_umask = unsafe { libc::umask(0) };

        // A save immediately after recovering a corrupt private file.
        let dir = Dir::new();
        let path = dir.file();
        let corrupt = b"{\"default_port\":";
        std::fs::write(&path, corrupt).unwrap();
        set(&path, 0o600);
        let saved = super::Settings {
            default_port: 9123,
            ..super::Settings::default()
        };
        super::save_settings_at(&mut Default::default(), &path, None, &saved, &[]).unwrap();
        let archive = crate::paths::recovery::archives_at(&path)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            (mode(&path), mode(&archive)),
            (0o600, 0o600),
            "save after recovery"
        );
        assert_eq!(std::fs::read(&archive).unwrap(), corrupt);
        assert_eq!(
            super::load_settings_at(&path, None).unwrap().default_port,
            9123
        );

        // A marker write immediately after recovery, at another restricted mode.
        let dir = Dir::new();
        let path = dir.file();
        std::fs::write(&path, corrupt).unwrap();
        set(&path, 0o640);
        super::rewrite_markers_at(&mut Default::default(), &path, false, |t| {
            super::kept_document(t, "ctx_size")
        })
        .unwrap();
        let archive = crate::paths::recovery::archives_at(&path)
            .unwrap()
            .pop()
            .unwrap();
        // The archive keeps the original's mode; the published store is owner-only.
        assert_eq!(
            (mode(&path), mode(&archive)),
            (0o600, 0o640),
            "marker write after recovery"
        );
        assert_eq!(std::fs::read(&archive).unwrap(), corrupt);
        assert!(!marks_of(&std::fs::read(&path).unwrap()).contains_key("ctx_size"));

        // The one-time record never restores execute bits.
        let dir = Dir::new();
        std::fs::write(dir.file(), r#"{"default_port":8123}"#).unwrap();
        set(&dir.file(), 0o750);
        assert!(super::record_ion_defaults_at(&dir.file()).unwrap());
        assert_eq!(mode(&dir.file()), 0o600, "one-time record");

        // Forget keeps a private file private.
        let dir = Dir::new();
        std::fs::write(
            dir.file(),
            r#"{"default_port":8123,"llama_server_path":"/e/llama-server"}"#,
        )
        .unwrap();
        set(&dir.file(), 0o600);
        let configured = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: Some("/f/llama-server".into()),
            presets_path: String::new(),
            settings_path: dir.file().to_string_lossy().into_owned(),
        };
        super::forget_unused_engine_path_at(&dir.file(), Some(&configured), "/e/llama-server")
            .unwrap();
        assert_eq!(mode(&dir.file()), 0o600, "forget");
        assert!(!parsed(&std::fs::read(dir.file()).unwrap()).contains_key("llama_server_path"));

        // A link to a private file publishes at its target.
        let dir = Dir::new();
        let target = dir.0.join("target.json");
        std::fs::write(&target, r#"{"default_port":8123}"#).unwrap();
        set(&target, 0o600);
        symlink(&target, dir.file()).unwrap();
        let loaded = super::load_settings_at(&dir.file(), None).unwrap();
        super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                default_port: 9000,
                ..loaded
            },
            &[],
        )
        .unwrap();
        assert!(std::fs::symlink_metadata(dir.file()).unwrap().is_symlink());
        assert_eq!(mode(&target), 0o600, "linked target");
        assert_eq!(
            parsed(&std::fs::read(&target).unwrap())["default_port"],
            9000
        );
        assert_eq!(dir.names(), vec!["settings.json", "target.json"]);

        unsafe { libc::umask(previous_umask) };
        std::fs::write(marker, b"").unwrap();
    }

    #[test]
    fn a_save_never_clears_or_rewrites_the_engine_path_in_settings() {
        let dir = Dir::new();
        let engine = r"D:\e\llama-server.exe";
        std::fs::write(
            dir.file(),
            format!(
                r#"{{"default_port":8123,"llama_server_path":{},"ctx_size":16384}}"#,
                serde_json::to_string(engine).unwrap()
            ),
        )
        .unwrap();
        // paths.json overrides the engine path with none: the app loads None.
        let configured = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: None,
            presets_path: String::new(),
            settings_path: dir.file().to_string_lossy().into_owned(),
        };
        let loaded = super::load_settings_at(&dir.file(), Some(&configured)).unwrap();
        assert_eq!(loaded.llama_server_path, None);
        // A Settings Save and a decision action's patch keep the stored path.
        let ctx_only = ["ctx_size".to_string()];
        let drops: [&[String]; 2] = [&[], &ctx_only];
        for drop in drops {
            super::save_settings_at(
                &mut Default::default(),
                &dir.file(),
                Some(&configured),
                &super::Settings {
                    ctx_size: Some(12000),
                    ..loaded.clone()
                },
                drop,
            )
            .unwrap();
            let file = parsed(&std::fs::read(dir.file()).unwrap());
            assert_eq!(
                file["llama_server_path"], engine,
                "a Save never clears a set engine path"
            );
            assert_eq!(file["ctx_size"], 12000);
        }
        // paths.json with another path: the stored one is not overwritten either.
        let other = crate::paths::PathSettings {
            llama_server_path: Some(r"D:\f\llama-server.exe".into()),
            ..configured
        };
        let loaded = super::load_settings_at(&dir.file(), Some(&other)).unwrap();
        super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            Some(&other),
            &loaded,
            &[],
        )
        .unwrap();
        assert_eq!(
            parsed(&std::fs::read(dir.file()).unwrap())["llama_server_path"],
            engine
        );
        // Without paths.json the stored path is the one in effect, and a Save
        // that sends none is refused and writes nothing.
        let loaded = super::load_settings_at(&dir.file(), None).unwrap();
        assert_eq!(loaded.llama_server_path.as_deref(), Some(engine));
        let before = std::fs::read(dir.file()).unwrap();
        assert!(super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                llama_server_path: None,
                ..loaded.clone()
            },
            &[]
        )
        .is_err());
        assert_eq!(std::fs::read(dir.file()).unwrap(), before);
        super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                default_port: 9000,
                ..loaded
            },
            &[],
        )
        .unwrap();
        assert_eq!(
            parsed(&std::fs::read(dir.file()).unwrap())["llama_server_path"],
            engine
        );
        // Without paths.json an absent key stays absent, and a change is still refused.
        std::fs::write(dir.file(), r#"{"default_port":8123}"#).unwrap();
        let loaded = super::load_settings_at(&dir.file(), None).unwrap();
        super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                default_port: 9000,
                ..loaded.clone()
            },
            &[],
        )
        .unwrap();
        assert!(!parsed(&std::fs::read(dir.file()).unwrap()).contains_key("llama_server_path"));
        assert!(super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            None,
            &super::Settings {
                llama_server_path: Some(engine.into()),
                ..loaded
            },
            &[]
        )
        .is_err());
    }

    #[test]
    fn the_unused_engine_path_is_the_stored_one_paths_json_overrides() {
        let dir = Dir::new();
        let engine = r"D:\e\llama-server.exe";
        let write = |value: &str| {
            std::fs::write(
                dir.file(),
                format!(r#"{{"default_port":8123,"llama_server_path":{value}}}"#),
            )
            .unwrap()
        };
        write(&serde_json::to_string(engine).unwrap());
        let paths = |engine: Option<&str>| crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: engine.map(String::from),
            presets_path: String::new(),
            settings_path: dir.file().to_string_lossy().into_owned(),
        };
        let unused = |configured: Option<&crate::paths::PathSettings>| {
            super::unused_engine_path_at(&dir.file(), configured).unwrap()
        };
        // paths.json sets another path, or none: the stored path is not in use.
        assert_eq!(
            unused(Some(&paths(Some(r"D:\f\llama-server.exe")))).as_deref(),
            Some(engine)
        );
        assert_eq!(unused(Some(&paths(None))).as_deref(), Some(engine));
        // paths.json sets the same path: nothing to show.
        assert_eq!(unused(Some(&paths(Some(engine)))), None);
        // Without paths.json the stored path is the one in effect.
        assert_eq!(unused(None), None);
        // A stored none, a blank path or an absent key is no path to adopt.
        for stored in ["null", r#""""#, r#""  ""#] {
            write(stored);
            assert_eq!(unused(Some(&paths(None))), None, "stored {stored}");
        }
        std::fs::write(dir.file(), r#"{"default_port":8123}"#).unwrap();
        assert_eq!(unused(Some(&paths(None))), None);
        // Reading writes nothing.
        let before = std::fs::read(dir.file()).unwrap();
        unused(Some(&paths(None)));
        assert_eq!(std::fs::read(dir.file()).unwrap(), before);
    }

    #[test]
    fn forget_removes_only_the_unused_engine_path_and_otherwise_changes_nothing() {
        let dir = Dir::new();
        let engine = r"D:\e\llama-server.exe";
        let original = format!(
            r#"{{"default_port":8123,"llama_server_path":{},"ctx_size":16384,"extra_args":null,"future_option":{{"a":[1,2.50,"x"]}},"extensions":{{"example.a":{{"v":1}}}}}}"#,
            serde_json::to_string(engine).unwrap()
        );
        let write = |text: &str| std::fs::write(dir.file(), text).unwrap();
        // paths.json sits beside settings.json; forget never touches it.
        let paths_file = dir.0.join("paths.json");
        std::fs::write(&paths_file, br#"{"fixture":"paths"}"#).unwrap();
        let paths_bytes = std::fs::read(&paths_file).unwrap();
        let paths = |engine: Option<&str>| crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: engine.map(String::from),
            presets_path: String::new(),
            settings_path: dir.file().to_string_lossy().into_owned(),
        };
        let forget = |configured: Option<&crate::paths::PathSettings>, stored: &str| {
            super::forget_unused_engine_path_at(&dir.file(), configured, stored)
        };

        // paths.json sets another path, then none: only the one key goes.
        for in_effect in [Some(r"D:\f\llama-server.exe"), None] {
            write(&original);
            forget(Some(&paths(in_effect)), engine).unwrap();
            let mut expected = parsed(original.as_bytes());
            expected.remove("llama_server_path");
            assert_eq!(
                parsed(&std::fs::read(dir.file()).unwrap()),
                expected,
                "paths.json sets {in_effect:?}"
            );
            // The other entries keep their order and their text, 2.50 included.
            assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), concat!("{\n",
                "  \"default_port\": 8123,\n  \"ctx_size\": 16384,\n  \"extra_args\": null,\n",
                "  \"future_option\": {\"a\":[1,2.50,\"x\"]},\n  \"extensions\": {\"example.a\":{\"v\":1}}\n}"));
            assert_eq!(
                super::unused_engine_path_at(&dir.file(), Some(&paths(in_effect))).unwrap(),
                None
            );
        }

        // Each refusal leaves the settings file byte for byte as it was.
        let refused = |configured: Option<&crate::paths::PathSettings>, stored: &str, why: &str| {
            let before = std::fs::read(dir.file()).unwrap();
            let error = forget(configured, stored).unwrap_err().to_string();
            assert!(
                error.contains(why) && error.contains("Nothing was changed"),
                "{error}"
            );
            assert_eq!(std::fs::read(dir.file()).unwrap(), before);
        };
        write(&original);
        // The paths file sets the same path: it is in use.
        refused(Some(&paths(Some(engine))), engine, "in use");
        // Without paths.json the stored path is the one in effect.
        refused(None, engine, "Without a paths file");
        // The file now holds another path than the one the user confirmed.
        refused(
            Some(&paths(None)),
            r"D:\g\llama-server.exe",
            "another engine path",
        );
        // No stored path: absent, none or blank.
        for text in [
            r#"{"default_port":8123}"#,
            r#"{"llama_server_path":null}"#,
            r#"{"llama_server_path":"  "}"#,
        ] {
            write(text);
            refused(Some(&paths(None)), engine, "no unused engine path");
        }

        assert_eq!(
            std::fs::read(&paths_file).unwrap(),
            paths_bytes,
            "paths.json is untouched"
        );
        assert_eq!(dir.names(), vec!["paths.json", "settings.json"]);
    }

    #[test]
    fn the_engine_path_reader_and_forget_hold_the_storage_lock_and_forget_reads_once_and_writes_atomically(
    ) {
        let source = include_str!("settings.rs");
        // Only the code before this test module, so a moved or renamed
        // function cannot be found in this test's own string literals.
        let source = &source[..source.find("\nmod tests {").expect("the test module")];
        // The body of a top-level function: from its signature to its closing brace at column 0.
        let body = |signature: &str| {
            let start = source
                .find(signature)
                .unwrap_or_else(|| panic!("{signature} is defined"));
            let end = start + source[start..].find("\n}").expect("the function ends");
            &source[start..end]
        };
        assert!(body("fn unused_engine_path_sync(").contains("storage_mutex().lock()"));
        assert!(body("pub async fn forget_unused_engine_path(").contains("storage_mutex().lock()"));
        // The cross-process locks, each bound for the whole scope (`let _ =`
        // would drop it at once) and taken after the storage mutex: forget
        // takes the settings lock; a path change takes settings, then
        // presets, before it saves.
        let settings_binding = "let _settings = lock_store(&root, Store::Settings)?";
        let presets_binding = "let _presets = lock_store(&root, Store::Presets)?";
        let forget_command = body("pub async fn forget_unused_engine_path(");
        let forget_position = |needle: &str| {
            forget_command
                .find(needle)
                .unwrap_or_else(|| panic!("forget_unused_engine_path calls {needle}"))
        };
        assert!(
            forget_position("storage_mutex().lock()") < forget_position(settings_binding),
            "forget takes the storage mutex before the settings lock"
        );
        let update = body("pub async fn update_paths(");
        let position = |needle: &str| {
            update
                .find(needle)
                .unwrap_or_else(|| panic!("update_paths calls {needle}"))
        };
        let settings_lock = position(settings_binding);
        let presets_lock = position(presets_binding);
        assert!(
            position("paths::storage_by(deadline)") < settings_lock,
            "update_paths takes the storage mutex before the settings lock"
        );
        assert!(
            settings_lock < presets_lock,
            "the settings lock comes first"
        );
        assert!(
            presets_lock < position("save_paths("),
            "both locks come before the save"
        );
        let forget = body("fn forget_unused_engine_path_at(");
        assert!(forget.contains("paths::atomic_write_store("));
        // One read: the entry removed is the one checked.
        assert_eq!(forget.matches("read_settings_text(").count(), 1);
        // Its own name only: no second read through unused_engine_path_at.
        assert_eq!(forget.matches("unused_engine_path_at(").count(), 1);
        assert!(!forget.contains("fs::write("));
    }

    #[test]
    fn a_save_after_forget_does_not_bring_the_engine_path_back() {
        let dir = Dir::new();
        let engine = r"D:\e\llama-server.exe";
        std::fs::write(
            dir.file(),
            format!(
                r#"{{"default_port":8123,"llama_server_path":{}}}"#,
                serde_json::to_string(engine).unwrap()
            ),
        )
        .unwrap();
        let configured = crate::paths::PathSettings {
            models_dir: String::new(),
            venv_path: None,
            llama_server_path: Some(r"D:\f\llama-server.exe".into()),
            presets_path: String::new(),
            settings_path: dir.file().to_string_lossy().into_owned(),
        };
        super::forget_unused_engine_path_at(&dir.file(), Some(&configured), engine).unwrap();
        let loaded = super::load_settings_at(&dir.file(), Some(&configured)).unwrap();
        super::save_settings_at(
            &mut Default::default(),
            &dir.file(),
            Some(&configured),
            &super::Settings {
                default_port: 9000,
                ..loaded
            },
            &[],
        )
        .unwrap();
        let file = parsed(&std::fs::read(dir.file()).unwrap());
        assert!(!file.contains_key("llama_server_path"), "{file:?}");
        assert_eq!(file["default_port"], 9000);
    }

    #[test]
    fn a_save_drops_the_record_of_fields_it_changes_or_names() {
        let ctx = shipped("ctx_size");
        let before = format!(r#"{{"default_port":8123,"future_option":true,"ctx_size":{ctx}}}"#);
        let migrated = super::migrated_document(&before).unwrap();
        let text = String::from_utf8(migrated).unwrap();
        let loaded: super::Settings = serde_json::from_str(&text).unwrap();

        // Untouched fields keep their record.
        let unchanged = super::saved_document(
            Some(&text),
            &super::Settings {
                default_port: 9000,
                ..loaded.clone()
            },
            &[],
        )
        .unwrap();
        assert_eq!(marks_of(&unchanged), super::shipped_values());
        assert_eq!(
            parsed(&unchanged)["defaults_notice"],
            true,
            "a save keeps the notice"
        );
        assert_eq!(parsed(&unchanged)["future_option"], true);

        // An edited field becomes the user's, also when edited back later.
        let edited = super::saved_document(
            Some(&text),
            &super::Settings {
                ctx_size: Some(12345),
                ..loaded.clone()
            },
            &[],
        )
        .unwrap();
        let mut expected = super::shipped_values();
        expected.remove("ctx_size");
        assert_eq!(marks_of(&edited), expected);
        let edited = String::from_utf8(edited).unwrap();
        let back = super::saved_document(Some(&edited), &loaded, &[]).unwrap();
        assert_eq!(parsed(&back)["ctx_size"], ctx);
        assert_eq!(marks_of(&back), expected);

        // A decision action's patch names its fields, so an equal value drops the record too.
        let patched = super::saved_document(
            Some(&text),
            &loaded,
            &["ctx_size".into(), "extensions/example.policy/v".into()],
        )
        .unwrap();
        assert_eq!(marks_of(&patched), expected);

        // A save to a missing file records the defaults it leaves alone.
        let fresh = super::saved_document(
            None,
            &super::Settings {
                ctx_size: Some(12345),
                ..super::Settings::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(marks_of(&fresh), expected);
        assert_eq!(parsed(&fresh)["defaults_notice"], false);
        // A save to an older file records it as the one-time record would.
        let older = super::saved_document(Some(&before), &loaded, &[]).unwrap();
        assert_eq!(marks_of(&older), super::shipped_values());
        assert_eq!(parsed(&older)["defaults_notice"], true);
    }

    #[test]
    fn keep_and_use_ion_default_change_only_the_record_and_that_field() {
        let dir = Dir::new();
        let before = r#"{"default_port":8123,"future_option":true}"#;
        std::fs::write(dir.file(), before).unwrap();
        assert!(super::record_ion_defaults_at(&dir.file()).unwrap());
        let field = "ctx_size";

        let kept = super::rewrite_markers_at(&mut Default::default(), &dir.file(), false, |t| {
            super::kept_document(t, field)
        })
        .unwrap();
        assert!(!kept.fields.contains_key(field));
        let file = parsed(&std::fs::read(dir.file()).unwrap());
        assert_eq!(
            file[field],
            shipped(field),
            "Keep writes an absent value out unchanged"
        );
        let settings = super::load_settings_at(&dir.file(), None).unwrap();
        assert_eq!(settings.field_value(field), Some(shipped(field)));
        assert!(!marks_of(&std::fs::read(dir.file()).unwrap()).contains_key(field));
        // Keeping again changes nothing.
        let bytes = std::fs::read(dir.file()).unwrap();
        super::rewrite_markers_at(&mut Default::default(), &dir.file(), false, |t| {
            super::kept_document(t, field)
        })
        .unwrap();
        assert_eq!(std::fs::read(dir.file()).unwrap(), bytes);

        // Use ion default after a user edit restores the value and its record.
        let edited = super::saved_document(
            Some(std::str::from_utf8(&bytes).unwrap()),
            &super::Settings {
                ctx_size: Some(12345),
                ..settings.clone()
            },
            &[],
        )
        .unwrap();
        std::fs::write(dir.file(), &edited).unwrap();
        let restored =
            super::rewrite_markers_at(&mut Default::default(), &dir.file(), false, |t| {
                super::restored_document(t, field)
            })
            .unwrap();
        assert_eq!(restored.fields.get(field), Some(&shipped(field)));
        let mut file = parsed(&std::fs::read(dir.file()).unwrap());
        assert_eq!(file[field], shipped(field));
        let mut previous = parsed(&edited);
        for key in [field, "ion_defaults", "defaults_notice"] {
            file.remove(key);
            previous.remove(key);
        }
        assert_eq!(file, previous, "nothing else changes");

        // Only this platform's launch defaults can be kept or restored.
        for other in ["threads", "recommended_flags", "default_port", "unknown"] {
            assert!(super::kept_document(None, other).is_err(), "{other}");
            assert!(super::restored_document(None, other).is_err(), "{other}");
        }
        if cfg!(windows) {
            assert!(super::restored_document(None, "n_gpu_layers").is_err());
        }

        // The notice is shown once.
        assert!(restored.notice);
        let dismissed = super::rewrite_markers_at(
            &mut Default::default(),
            &dir.file(),
            false,
            super::dismissed_document,
        )
        .unwrap();
        assert!(!dismissed.notice);
        assert_eq!(dismissed.fields, restored.fields);
        let bytes = std::fs::read(dir.file()).unwrap();
        super::rewrite_markers_at(
            &mut Default::default(),
            &dir.file(),
            false,
            super::dismissed_document,
        )
        .unwrap();
        assert_eq!(std::fs::read(dir.file()).unwrap(), bytes);
        assert_eq!(dir.names(), vec!["settings.json"]);
    }

    #[cfg(not(target_os = "macos"))] // MLX takes no launch default from Settings
    #[test]
    fn a_stop_recorded_before_the_record_existed_still_applies_after_it_keep_and_restore() {
        use crate::launch_policy::{
            fingerprint, stop_record::launch_fingerprint, ExtensionValues, Provenance,
        };
        let dir = Dir::new();
        let config: crate::commands::server::ServerConfig = serde_json::from_value(
            serde_json::json!({"model_path": "/m/x.gguf", "host": "127.0.0.1", "port": 8080}),
        )
        .unwrap();
        let none = ExtensionValues::new();
        // The launch record and fingerprint for these Settings, and the context's source.
        let launch = |settings: &super::Settings| {
            let mut resolved = crate::engine::launch::test_resolved();
            resolved.groups = crate::engine::llamacpp::plain_launch_groups(&config, settings);
            resolved.extra_at = resolved.groups.len();
            let record = crate::engine::launch::assemble(&resolved).record;
            let source = record
                .args
                .iter()
                .find(|g| g.words.first().is_some_and(|w| w == "--ctx-size"))
                .map(|g| g.provenance);
            (record, source)
        };
        std::fs::write(
            dir.file(),
            format!(
                r#"{{"default_port":8123,"ctx_size":{}}}"#,
                shipped("ctx_size")
            ),
        )
        .unwrap();
        // A build before ion defaults read every Settings value as Settings
        // and hashed the record as it stood.
        let mut before_marker = super::load_settings_at(&dir.file(), None).unwrap();
        before_marker.held_defaults.clear();
        let (old_record, old_source) = launch(&before_marker);
        assert_eq!(old_source, Some(Provenance::Settings));
        let stopped = fingerprint(&(&old_record, &none, &none));
        let now = |expected| {
            let (record, source) = launch(&super::load_settings_at(&dir.file(), None).unwrap());
            assert_eq!(source, Some(expected));
            assert_eq!(
                record.argv(),
                old_record.argv(),
                "the command never changes"
            );
            assert_eq!(
                launch_fingerprint(&record, &none, &none),
                stopped,
                "the stop still applies"
            );
        };
        now(Provenance::IonDefault); // read before the one-time record
        assert!(super::record_ion_defaults_at(&dir.file()).unwrap());
        now(Provenance::IonDefault);
        super::rewrite_markers_at(&mut Default::default(), &dir.file(), false, |t| {
            super::kept_document(t, "ctx_size")
        })
        .unwrap();
        now(Provenance::Settings);
        super::rewrite_markers_at(&mut Default::default(), &dir.file(), false, |t| {
            super::restored_document(t, "ctx_size")
        })
        .unwrap();
        now(Provenance::IonDefault);
    }

    #[test]
    fn a_desktop_save_and_a_concurrent_launcher_load_lose_no_update() {
        let dir = std::sync::Arc::new(Dir::new());
        std::fs::write(dir.file(), r#"{"default_port":8123,"future_option":true}"#).unwrap();
        assert!(super::record_ion_defaults_at(&dir.file()).unwrap());
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = {
            let (dir, done) = (dir.clone(), done.clone());
            std::thread::spawn(move || {
                let mut loads = 0;
                while !done.load(std::sync::atomic::Ordering::Relaxed) || loads == 0 {
                    // Another process: it holds no in-process lock, and every load is whole.
                    let settings = super::load_settings_at(&dir.file(), None)
                        .expect("a load never sees a partial file");
                    assert!(settings.default_port >= 8123);
                    loads += 1;
                }
                loads
            })
        };
        let mut last = None;
        for port in 9000..9040u16 {
            let text = std::fs::read_to_string(dir.file()).unwrap();
            let current: super::Settings = serde_json::from_str(&text).unwrap();
            let next = super::Settings {
                default_port: port,
                ..current
            };
            if super::save_settings_at(&mut Default::default(), &dir.file(), None, &next, &[])
                .is_ok()
            {
                last = Some(port);
            }
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);
        let bytes = std::fs::read(dir.file()).unwrap();
        let file = parsed(&bytes);
        assert_eq!(
            file["default_port"],
            last.expect("saves succeed") as u64,
            "the last save is the file"
        );
        assert_eq!(file["future_option"], true);
        assert_eq!(
            marks_of(&bytes),
            super::shipped_values(),
            "untouched fields keep their record"
        );
        assert_eq!(last, Some(9039), "no save is lost");
    }

    #[test]
    fn saving_defaults_preserves_unknown_settings_after_migration() {
        let settings = super::Settings {
            default_port: 9090,
            ..Default::default()
        };
        let bytes = super::saved_document(
            Some(r#"{"default_port":8080,"future_option":{"enabled":true}}"#),
            &settings,
            &[],
        )
        .unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved["default_port"], 9090);
        assert_eq!(saved["future_option"]["enabled"], true);
        assert!(super::saved_document(Some("[]"), &settings, &[]).is_err());
        assert!(super::saved_document(Some("broken json"), &settings, &[]).is_err());
    }

    use super::serving::{
        cgroup_in_unit, launchctl_pid, listen_inodes, lsof_listens_on, socket_inode,
    };
    use super::unit::{
        exec_program, parse_show, systemd_env_quote, systemd_quote, tui_conflict, unit_text,
        UnitState, WAIT_SCRIPT,
    };

    #[test]
    fn program_word_doubles_percent_and_nothing_else() {
        let bin = "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server";
        assert_eq!(exec_program(bin).unwrap(), bin);
        assert_eq!(
            exec_program("/data/100%/llama-server").unwrap(),
            "/data/100%%/llama-server"
        );
        // systemd never expands $ in the program word, so it is not doubled.
        assert_eq!(
            exec_program("/opt/a$b/llama-server").unwrap(),
            "/opt/a$b/llama-server"
        );
    }

    #[test]
    fn program_word_refuses_what_a_unit_cannot_run() {
        for (path, what) in [
            ("/opt/My Models/llama-server", "whitespace"),
            ("/opt/a\u{a0}b/llama-server", "whitespace"),
            ("/opt/it's/llama-server", "quotes"),
            ("/opt/a\"b/llama-server", "quotes"),
            (r"/opt/a\b/llama-server", "backslashes"),
            ("/opt/a\nb/llama-server", "control characters"),
            ("/opt/a\tb/llama-server", "control characters"),
            ("/opt/a\u{7f}b/llama-server", "control characters"),
            ("/opt/llama-*/llama-server", "glob characters"),
            ("/opt/v?/llama-server", "glob characters"),
            ("/opt/[x]/llama-server", "glob characters"),
            ("bin/llama-server", "absolute"),
        ] {
            let err = exec_program(path).unwrap_err().to_string();
            assert!(err.contains(what), "{path:?}: {err}");
        }
        let err = exec_program("/opt/My Models/llama-server")
            .unwrap_err()
            .to_string();
        assert!(err.contains("Move llama-server to a path without"), "{err}");
    }

    #[test]
    fn arguments_escape_quotes_backslashes_and_double_percent_and_dollar() {
        assert_eq!(
            systemd_quote("/m/My Models/x.gguf").unwrap(),
            r#""/m/My Models/x.gguf""#
        );
        assert_eq!(
            systemd_quote("/m/100%/a$b.gguf").unwrap(),
            r#""/m/100%%/a$$b.gguf""#
        );
        assert_eq!(systemd_quote("$HOME").unwrap(), r#""$$HOME""#);
        assert_eq!(
            systemd_quote(r#"{"a":"b\c"}"#).unwrap(),
            r#""{\"a\":\"b\\c\"}""#
        );
        assert_eq!(systemd_quote("it's").unwrap(), r#""it's""#);
    }

    #[test]
    fn environment_assignments_keep_dollar() {
        assert_eq!(
            systemd_env_quote("AMD_VULKAN_ICD=RADV").unwrap(),
            r#""AMD_VULKAN_ICD=RADV""#
        );
        assert_eq!(systemd_env_quote("FOO=a$b%c").unwrap(), r#""FOO=a$b%%c""#);
        assert_eq!(systemd_env_quote(r#"X=a"b\c"#).unwrap(), r#""X=a\"b\\c""#);
    }

    #[test]
    fn line_breaks_and_nul_are_refused_not_replaced() {
        for s in ["a\nb", "a\rb", "a\r\nb", "\n", "a\0b", "\0"] {
            assert!(systemd_quote(s)
                .unwrap_err()
                .to_string()
                .contains("a line break or a NUL byte"));
            assert!(systemd_env_quote(s)
                .unwrap_err()
                .to_string()
                .contains("a line break or a NUL byte"));
        }
        let bin = "/opt/llama-server";
        let ok = |name: &str, arg: &str, env: &str, model: &str| {
            unit_text(
                name,
                bin,
                &[arg.to_string()],
                &[("V".to_string(), env.to_string())],
                model,
            )
        };
        assert!(ok("Big", "--model", "RADV", "/m/x.gguf").is_ok());
        for (name, arg, env, model) in [
            (
                "Big\nExecStartPre=/bin/evil",
                "--model",
                "RADV",
                "/m/x.gguf",
            ),
            (
                "Big",
                "/m/x.gguf\nExecStartPre=/bin/evil",
                "RADV",
                "/m/x.gguf",
            ),
            ("Big", "--model", "RADV\rx", "/m/x.gguf"),
            (
                "Big",
                "--model",
                "RADV",
                "/m/x.gguf\nExecStartPre=/bin/evil",
            ),
            // systemd also ends a line at NUL: the name is a comment line.
            (
                "Big\0[Service]\0ExecStartPre=/usr/bin/touch /tmp/x",
                "--model",
                "RADV",
                "/m/x.gguf",
            ),
            (
                "Big",
                "--model\0ExecStartPre=/bin/evil",
                "RADV",
                "/m/x.gguf",
            ),
            ("Big", "--model", "RADV\0x", "/m/x.gguf"),
        ] {
            let err = ok(name, arg, env, model).unwrap_err().to_string();
            assert!(err.contains("a line break or a NUL byte"), "{err}");
        }
    }

    #[test]
    fn unit_text_waits_a_bounded_time_for_its_files_and_limits_starts_per_hour() {
        let bin = "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server";
        let model = "/home/u/models/My 100% Models/x-Q4_K_M.gguf";
        let text = unit_text(
            "Llama 70B",
            bin,
            &[
                "--model".into(),
                model.into(),
                "--alias".into(),
                "$HOME".into(),
            ],
            &[("AMD_VULKAN_ICD".into(), "RADV".into())],
            model,
        )
        .unwrap();
        let wait = format!(
            "ExecStartPre=/bin/sh \"-c\" {} \"ion-llm-wait\" \"300\" \
             \"/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server\" \
             \"/home/u/models/My 100%% Models/x-Q4_K_M.gguf\"",
            systemd_quote(WAIT_SCRIPT).unwrap()
        );
        assert_eq!(
            text,
            format!(
                "# ion-llm-preset: Llama 70B\n\
                 [Unit]\n\
                 Description=Ion inference server\n\
                 StartLimitIntervalSec=3600\n\
                 StartLimitBurst=5\n\
                 \n\
                 [Service]\n\
                 Type=simple\n\
                 Environment=\"AMD_VULKAN_ICD=RADV\"\n\
                 {wait}\n\
                 TimeoutStartSec=330\n\
                 ExecStart=/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server \"--model\" \
                 \"/home/u/models/My 100%% Models/x-Q4_K_M.gguf\" \"--alias\" \"$$HOME\"\n\
                 Restart=on-failure\n\
                 RestartSec=5\n\
                 \n\
                 [Install]\n\
                 WantedBy=default.target\n"
            )
        );
        assert!(!text.contains("network"));
        assert!(!text.contains("infinity"));
        // The script's $ reach sh doubled, so systemd expands none of them.
        assert!(
            wait.contains(r#"waited=$$((waited + 5)); done; echo \"ion-llm: found $$f\""#),
            "{wait}"
        );
    }

    /// What systemd makes of one double-quoted ExecStart= word written by
    /// systemd_quote: the quotes go, `\\` and `\"` are its only C-style
    /// escapes (systemd.syntax(7)), `%%` is % and `$$` is $.
    fn systemd_unquote(word: &str) -> String {
        let inner = word
            .strip_prefix('"')
            .and_then(|w| w.strip_suffix('"'))
            .unwrap();
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.push(chars.next().unwrap()),
                '%' | '$' => {
                    assert_eq!(chars.next(), Some(c), "a lone {c} in {word}");
                    out.push(c);
                }
                c => out.push(c),
            }
        }
        out
    }

    #[test]
    fn quoted_words_reach_the_program_unchanged() {
        for word in [
            WAIT_SCRIPT,
            "/m/My 100% Models/a$b.gguf",
            r#"{"a":"b\c"}"#,
            "it's",
        ] {
            assert_eq!(systemd_unquote(&systemd_quote(word).unwrap()), word);
        }
    }

    #[cfg(unix)]
    mod wait_script {
        use super::WAIT_SCRIPT;
        use crate::commands::models::test_dirs::{write_file, TempDir};
        use crate::commands::server::FORKS;
        use std::io::{BufRead, BufReader, Read};
        use std::process::{Command, Stdio};

        /// `sh -c WAIT_SCRIPT ion-llm-wait <limit> <paths>`, as ExecStartPre runs it.
        fn wait(limit: &str, paths: &[&str]) -> Command {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", WAIT_SCRIPT, "ion-llm-wait", limit])
                .args(paths);
            cmd
        }

        #[test]
        fn it_returns_at_once_when_its_paths_exist() {
            let _forking = FORKS.blocking_read();
            let out = wait("300", &["/", "/bin/sh"]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
        }

        #[test]
        fn it_gives_up_with_a_message_when_its_time_is_up() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("waitgone");
            let gone = dir.path().join("deleted.gguf");
            let gone = gone.to_str().unwrap();
            let out = wait("0", &["/bin/sh", gone]).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            let journal = String::from_utf8_lossy(&out.stdout);
            assert_eq!(
                journal.lines().collect::<Vec<_>>(),
                [
                    format!("ion-llm: waiting up to 0 s for {gone} (is its drive mounted?)"),
                    format!(
                        "ion-llm: gave up: {gone} did not appear within 0 s. Mount its drive, or \
                         point ion's default preset at a model that exists and install \
                         auto-start again."
                    ),
                ]
            );
        }

        #[test]
        fn it_goes_on_once_a_missing_file_appears() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("waitmount");
            let model = dir.path().join("mnt/data/x.gguf");
            let model_arg = model.to_str().unwrap().to_string();
            let mut child = wait("60", &[&model_arg])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut journal = BufReader::new(child.stdout.take().unwrap());
            let mut first = String::new();
            journal.read_line(&mut first).unwrap();
            assert_eq!(
                first.trim_end(),
                format!("ion-llm: waiting up to 60 s for {model_arg} (is its drive mounted?)")
            );
            // The drive turns up while the script sleeps.
            write_file(&model, 1);
            let status = child.wait().unwrap();
            let mut rest = String::new();
            journal.read_to_string(&mut rest).unwrap();
            assert!(status.success(), "{status:?}: {rest}");
            assert_eq!(rest.trim_end(), format!("ion-llm: found {model_arg}"));
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn extra_args_check_names_problems_and_other_splits() {
        use serde_json::json;
        let check = |v: &str| serde_json::to_value(super::extra_args_check(v)).unwrap();
        assert_eq!(
            check("-b 512 --alias #1"),
            json!({"problem": null, "resplit": null})
        );
        assert_eq!(
            check("--alias 'Llama 3'"),
            json!({
                "problem": null,
                "resplit": {"now": ["--alias", "Llama 3"], "before": ["--alias", "'Llama", "3'"]}
            })
        );
        let refused = check("--alias 'x --port 9000");
        assert!(
            refused["problem"]
                .as_str()
                .unwrap()
                .contains("unclosed quote"),
            "{refused}"
        );
        assert_eq!(refused["resplit"], serde_json::Value::Null);
        let managed = check("--port 9000");
        assert!(
            managed["problem"]
                .as_str()
                .unwrap()
                .starts_with("set --port, which ion manages"),
            "{managed}"
        );
    }

    #[test]
    fn show_output_is_split_per_unit() {
        // The layout systemd 259 prints for two units with -p.
        let text = "Id=ion-llm.service\nLoadState=loaded\nActiveState=failed\n\
                    SubState=failed\nUnitFileState=enabled\nResult=start-limit-hit\n\
                    ExecMainPID=4242\n\n\
                    Id=llama-server.service\nLoadState=not-found\nActiveState=inactive\n\
                    SubState=dead\nUnitFileState=\nResult=success\nExecMainPID=0\n";
        let units = parse_show(text);
        let ion = &units["ion-llm.service"];
        assert_eq!(
            *ion,
            UnitState {
                load_state: "loaded".into(),
                active_state: "failed".into(),
                sub_state: "failed".into(),
                result: "start-limit-hit".into(),
                unit_file_state: "enabled".into(),
                main_started: true,
            }
        );
        assert!(ion.enabled() && !ion.running());
        assert!(!ion.gave_up_on_files() && !ion.waits_for_files());
        let tui = &units["llama-server.service"];
        assert_eq!(
            (tui.load_state.as_str(), tui.unit_file_state.as_str()),
            ("not-found", "")
        );
        assert!(!tui.enabled() && !tui.running() && !tui.main_started);
        assert!(parse_show("").is_empty());
        assert!(parse_show("Failed to connect to bus: No medium found\n").is_empty());
    }

    #[test]
    fn a_wait_for_files_is_told_from_a_server_that_exited() {
        let unit = |active: &str, sub: &str, result: &str, main_started: bool| UnitState {
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: sub.into(),
            result: result.into(),
            unit_file_state: "enabled".into(),
            main_started,
        };
        // ExecStartPre is waiting.
        assert!(unit("activating", "start-pre", "success", false).waits_for_files());
        // The last start gave up on its files; systemd starts it again soon ...
        let retry = unit("activating", "auto-restart", "exit-code", false);
        assert!(retry.waits_for_files() && !retry.gave_up_on_files());
        // ... until the start limit: then it failed before llama-server ran.
        let gave_up = unit("failed", "failed", "exit-code", false);
        assert!(gave_up.gave_up_on_files() && !gave_up.waits_for_files());
        // systemd's start timeout cut a wait short: that gave up too.
        // start-limit-hit, listed for completeness, counts as a give-up too.
        assert!(unit("activating", "auto-restart", "timeout", false).waits_for_files());
        assert!(unit("failed", "failed", "timeout", false).gave_up_on_files());
        assert!(unit("failed", "failed", "start-limit-hit", false).gave_up_on_files());
        // A wait killed by a signal outside a stop did not give up, but
        // systemd starts the unit again, and that start waits for them too.
        assert!(unit("activating", "auto-restart", "signal", false).waits_for_files());
        // llama-server itself exited: no file is missing.
        let crashed = unit("activating", "auto-restart", "signal", true);
        assert!(!crashed.waits_for_files() && !crashed.gave_up_on_files());
        assert!(!unit("failed", "failed", "exit-code", true).gave_up_on_files());
        assert!(!unit("active", "running", "success", true).waits_for_files());
    }

    #[test]
    fn a_stop_during_the_wait_is_no_give_up() {
        // What systemd 259 reports after `systemctl --user stop` while
        // ExecStartPre waits for a missing model: the wait is killed, which
        // fails the unit with Result=signal before llama-server ran.
        let text = "Id=ion-llm.service\nLoadState=loaded\nActiveState=failed\n\
                    SubState=failed\nUnitFileState=enabled\nResult=signal\nExecMainPID=0\n";
        let stopped = &parse_show(text)["ion-llm.service"];
        assert!(!stopped.main_started);
        assert!(!stopped.gave_up_on_files() && !stopped.waits_for_files());
    }

    #[test]
    fn tui_unit_conflicts_when_enabled_or_running() {
        let unit = |active: &str, sub: &str, file: &str| UnitState {
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: sub.into(),
            result: "success".into(),
            unit_file_state: file.into(),
            main_started: false,
        };
        assert_eq!(tui_conflict(&unit("inactive", "dead", "")), None);
        assert_eq!(tui_conflict(&unit("inactive", "dead", "disabled")), None);
        assert_eq!(tui_conflict(&unit("failed", "failed", "disabled")), None);
        let enabled = tui_conflict(&unit("inactive", "dead", "enabled")).unwrap();
        assert!(enabled.contains("is enabled."), "{enabled}");
        assert!(enabled.contains("systemctl --user disable --now llama-server.service"));
        // A crash-looping unit waits in activating/auto-restart.
        let looping = tui_conflict(&unit("activating", "auto-restart", "disabled")).unwrap();
        assert!(looping.contains("is running."), "{looping}");
        let both = tui_conflict(&unit("active", "running", "enabled")).unwrap();
        assert!(both.contains("enabled and running"), "{both}");
    }

    #[test]
    fn the_log_tail_drops_a_partial_first_line_and_keeps_the_last_lines() {
        let dir = crate::commands::models::test_dirs::TempDir::new("autostart-log-tail");
        let path = dir.path().join("autostart.log");
        assert!(super::read_log_tail(&path, 64, 10).unwrap().is_empty());
        std::fs::write(&path, "first line\nsecond\nthird\nfourth\n").unwrap();
        assert_eq!(
            super::read_log_tail(&path, 1024, 2).unwrap(),
            vec!["third", "fourth"]
        );
        // 15 bytes from the end start inside "second".
        assert_eq!(
            super::read_log_tail(&path, 15, 10).unwrap(),
            vec!["third", "fourth"]
        );
        #[cfg(unix)]
        {
            let link = dir.path().join("alias.log");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(super::read_log_tail(&link, 1024, 10).is_err());
        }
    }

    #[test]
    fn only_the_cgroup_v2_unit_itself_owns_a_process() {
        let unit = "ion-llm.service";
        let service =
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/ion-llm.service\n";
        assert!(cgroup_in_unit(service, unit));
        assert!(!cgroup_in_unit(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/not-ion-llm.service\n",
            unit
        ));
        assert!(!cgroup_in_unit(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-konsole.scope\n",
            unit
        ));
        assert!(!cgroup_in_unit(
            "1:name=systemd:/user.slice/ion-llm.service\n0::/\n",
            unit
        ));
        assert!(!cgroup_in_unit("", unit));
    }

    #[test]
    fn listen_inodes_match_the_address_and_port_in_the_listen_state_only() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41001 1 0 100 0 0 10 0\n\
   1: 0100007F:1F90 0100007F:D2A4 01 00000000:00000000 00:00000000 00000000  1000        0 41002 1 0 20 4 30 10 -1\n\
   2: 0100007F:2694 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41003 1 0 100 0 0 10 0\n\
   3: 0200007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41004 1 0 100 0 0 10 0\n";
        assert_eq!(
            listen_inodes(table, "127.0.0.1:8080".parse().unwrap()),
            vec![41001]
        );
        assert_eq!(
            listen_inodes(table, "127.0.0.2:8080".parse().unwrap()),
            vec![41004]
        );
        assert_eq!(
            listen_inodes(table, "127.0.0.1:9876".parse().unwrap()),
            vec![41003]
        );
        assert!(listen_inodes(table, "127.0.0.1:8081".parse().unwrap()).is_empty());
        assert!(listen_inodes(table, "[::1]:8080".parse().unwrap()).is_empty());
        let tcp6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 52001 1 0 100 0 0 10 0\n";
        assert_eq!(
            listen_inodes(tcp6, "[::1]:8080".parse().unwrap()),
            vec![52001]
        );
        assert!(listen_inodes(tcp6, "127.0.0.1:8080".parse().unwrap()).is_empty());
    }

    #[test]
    fn listen_inodes_only_match_wildcards_of_the_peers_family() {
        let tables = "sl local_address rem_address st queue timer retrnsmt uid timeout inode\n\
   0: 00000000:1F90 00000000:0000 0A 0 0 0 1000 0 41001\n\
   1: 00000000000000000000000000000000:1F90 00000000000000000000000000000000:0000 0A 0 0 0 1000 0 41002\n\
   2: invalid:1F90 00000000:0000 0A 0 0 0 1000 0 41003\n\
   3: 00000000:1F90\n";
        assert_eq!(
            listen_inodes(tables, "127.0.0.1:8080".parse().unwrap()),
            vec![41001]
        );
        assert_eq!(
            listen_inodes(tables, "[::1]:8080".parse().unwrap()),
            vec![41002]
        );
        assert!(listen_inodes(tables, "[::1]:8081".parse().unwrap()).is_empty());
    }

    #[test]
    fn lsof_listener_fields_match_the_responding_address() {
        let v4 = "127.0.0.1:8080".parse().unwrap();
        let v6 = "[::1]:8080".parse().unwrap();
        assert!(lsof_listens_on("p812\nf7\nn127.0.0.1:8080\n", v4));
        assert!(!lsof_listens_on("p812\nf7\nn127.0.0.2:8080\n", v4));
        assert!(lsof_listens_on("p812\nf7\nn[::1]:8080\n", v6));
        assert!(!lsof_listens_on("p812\nf7\nn[::2]:8080\n", v6));
        assert!(!lsof_listens_on("p812\nf7\nn[::]:8080\n", v4));
        assert!(!lsof_listens_on("p812\nf7\nn0.0.0.0:8080\n", v6));
        // The lsof invocation has already selected the peer's IP family.
        assert!(lsof_listens_on("p812\nf7\nn*:8080\n", v4));
        assert!(lsof_listens_on("p812\nf7\nn*:8080\n", v6));
        for output in [
            "p812\n",
            "n*:9090\n",
            "nlocalhost:8080\n",
            "n*:invalid\n",
            "n127.0.0.1:8080->127.0.0.2:60000\n",
        ] {
            assert!(!lsof_listens_on(output, v4), "{output}");
        }
    }

    #[test]
    fn socket_inode_reads_socket_links_only() {
        assert_eq!(socket_inode("socket:[41001]"), Some(41001));
        assert_eq!(socket_inode("pipe:[41001]"), None);
        assert_eq!(socket_inode("/dev/dri/renderD128"), None);
    }

    #[test]
    fn launchctl_pid_is_read_when_the_job_runs() {
        let running =
            "{\n\t\"LimitLoadToSessionType\" = \"Aqua\";\n\t\"Label\" = \"com.ion-llm.app\";\n\
                       \t\"PID\" = 812;\n\t\"LastExitStatus\" = 0;\n};\n";
        assert_eq!(launchctl_pid(running), Some(812));
        let loaded = "{\n\t\"Label\" = \"com.ion-llm.app\";\n\t\"LastExitStatus\" = 256;\n};\n";
        assert_eq!(launchctl_pid(loaded), None);
    }

    /// Work that stalls while it holds the path admission lock, or the
    /// storage mutex, makes Save paths report busy within the path wait and
    /// change no file, also after the work returns. A retry then saves.
    /// Isolated: it holds the process-wide storage mutex.
    #[test]
    fn update_paths_reports_busy_while_admission_is_held_and_changes_nothing() {
        use crate::error::ConflictKind;
        use crate::paths::root_tests::{files, fixed, isolated, Stalled};
        use std::fs;
        use std::sync::Arc;
        use std::time::Duration;
        if !isolated(
            "commands::settings::tests::update_paths_reports_busy_while_admission_is_held_and_changes_nothing",
        ) {
            return;
        }
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = crate::commands::models::test_dirs::TempDir::new("stalled-save-paths");
        let root = fixed(dir.path());
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(dir.path().join("models")).unwrap();
        fs::write(config.join("settings.json"), b"{\"default_port\":8123}\n").unwrap();
        fs::write(
            config.join("presets.json"),
            b"{\"presets\":[],\"default_id\":null}\n",
        )
        .unwrap();
        let request = crate::paths::PathSettings {
            models_dir: dir.path().join("models").to_string_lossy().into_owned(),
            venv_path: None,
            llama_server_path: None,
            settings_path: config.join("settings.json").to_string_lossy().into_owned(),
            presets_path: config.join("presets.json").to_string_lossy().into_owned(),
        };
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root)
            .with_path_wait(Duration::from_millis(40));
        let snapshot = || {
            files(dir.path())
                .into_iter()
                .map(|name| {
                    let bytes = fs::read(dir.path().join(&name)).unwrap();
                    (name, bytes)
                })
                .collect::<Vec<_>>()
        };
        let before = snapshot();

        for held in ["admission", "storage"] {
            let stalled = if held == "admission" {
                let admission = Arc::clone(&state.path_change_lock);
                Stalled::holding(move || admission.blocking_lock_owned())
            } else {
                Stalled::holding(|| crate::paths::storage_mutex().lock().unwrap())
            };
            let saved = runtime
                .block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(10),
                        super::update_paths(request.clone(), true, state.clone()),
                    )
                    .await
                })
                .expect("Save paths gave up while the stalled work held its lock");
            let error = saved.expect_err(held);
            assert_eq!(
                error.conflict_kind(),
                Some(ConflictKind::PathsBusy),
                "{held}"
            );
            assert_eq!(snapshot(), before, "{held}: nothing was written");
            stalled.release();
            assert_eq!(snapshot(), before, "{held}: no save ran late");
        }

        let saved = runtime
            .block_on(super::update_paths(request.clone(), true, state.clone()))
            .unwrap();
        assert!(matches!(saved, super::PathsUpdate::Saved { paths } if paths == request));
        assert!(config.join("paths.json").is_file());
    }
    /// The path wait bounds admission and the storage mutex together: work
    /// that holds admission for most of the wait and then lets go, while
    /// other work holds the storage mutex, leaves Save paths only the rest
    /// of the same wait, not a second whole one. Isolated: it holds the
    /// process-wide storage mutex.
    #[test]
    fn save_paths_waits_for_both_path_locks_within_one_path_wait() {
        use crate::error::ConflictKind;
        use crate::paths::root_tests::{fixed, isolated, Stalled};
        use std::sync::{mpsc, Arc};
        use std::time::{Duration, Instant};
        if !isolated(
            "commands::settings::tests::save_paths_waits_for_both_path_locks_within_one_path_wait",
        ) {
            return;
        }
        let wait = Duration::from_secs(2);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = crate::commands::models::test_dirs::TempDir::new("one-path-wait");
        let root = fixed(dir.path());
        let config = root.config_dir().unwrap();
        std::fs::create_dir_all(&config).unwrap();
        let request = crate::paths::PathSettings {
            models_dir: dir.path().join("models").to_string_lossy().into_owned(),
            venv_path: None,
            llama_server_path: None,
            settings_path: config.join("settings.json").to_string_lossy().into_owned(),
            presets_path: config.join("presets.json").to_string_lossy().into_owned(),
        };
        let state =
            crate::AppState::with_data_root(crate::Extensions::none(), root).with_path_wait(wait);
        let storage = Stalled::holding(|| crate::paths::storage_mutex().lock().unwrap());
        let (held, admission_held) = mpsc::channel();
        let admission = Arc::clone(&state.path_change_lock);
        let holder = std::thread::spawn(move || {
            let guard = admission.blocking_lock_owned();
            held.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            drop(guard);
        });
        admission_held.recv().unwrap();

        let started = Instant::now();
        let saved = runtime.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(10),
                super::update_paths(request, true, state.clone()),
            )
            .await
        });
        let took = started.elapsed();
        holder.join().unwrap();
        storage.release();
        let error = saved
            .expect("Save paths gave up while the storage mutex was held")
            .expect_err("the storage mutex is still held");
        assert_eq!(error.conflict_kind(), Some(ConflictKind::PathsBusy));
        // One wait ends at 2 s; an admission wait followed by a whole storage
        // wait would end at 3.5 s.
        assert!(took < Duration::from_millis(2900), "busy after {took:?}");
    }
}
