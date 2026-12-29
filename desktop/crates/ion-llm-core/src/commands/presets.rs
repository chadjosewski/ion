use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::commands::server::ServerConfig;
use crate::launch_policy::{Decision, ExtensionValues};
use crate::option_guard::{self, Admission, Asked, OptionsAnswer, OptionsConfirmation};
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

pub mod removal;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub model_path: String,
    pub host: String,
    pub port: u16,
    pub created_at: u64,
    // llama.cpp options (absent in presets saved before the Linux port).
    #[serde(default)]
    pub ctx_size: Option<u32>,
    #[serde(default)]
    pub n_gpu_layers: Option<i32>,
    #[serde(default)]
    pub threads: Option<u32>,
    #[serde(default)]
    pub extra_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<Box<crate::engine::advanced::AdvancedOptions>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonloopback_confirmed_at: Option<String>,
    /// Prevent a hand-edited host from inheriting confirmation for another bind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonloopback_confirmed_host: Option<String>,
    /// The answer for options that let a model or a client act on this
    /// computer; None when there is none, or none this version can read.
    #[serde(
        default,
        deserialize_with = "crate::option_guard::lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub options_confirmed: Option<OptionsAnswer>,
    /// Launch policy extension values, keyed by extension id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: ExtensionValues,
    /// Fields this version does not recognize, kept through every write.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl Preset {
    pub(crate) fn server_config(&self) -> crate::commands::server::ServerConfig {
        crate::commands::server::ServerConfig {
            preset_id: Some(self.id.clone()),
            model_path: self.model_path.clone(),
            host: self.host.clone(),
            port: self.port,
            ctx_size: self.ctx_size,
            n_gpu_layers: self.n_gpu_layers,
            threads: self.threads,
            extra_args: self.extra_args.clone(),
            advanced: self.advanced.clone(),
            extensions: self.extensions.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PresetConfirmation {
    ConfirmNonloopback,
}

/// Keep the original successful Preset response compatible with older callers.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PresetWriteResult {
    Saved(Box<Preset>),
    Confirmation(PresetConfirmation),
    Options(OptionsConfirmation),
    Refused(PresetRefusal),
}

/// A launch policy extension refused the save; nothing was written.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PresetRefusal {
    Refused { decision: Decision },
}

fn confirm_result() -> PresetWriteResult {
    PresetWriteResult::Confirmation(PresetConfirmation::ConfirmNonloopback)
}

/// What a save of `config` has to ask first, if anything: about its network
/// access, about its options, which `answer` may have confirmed, or both.
fn save_question(
    root: &DataRoot,
    config: &ServerConfig,
    confirmed: bool,
    answer: Option<&OptionsAnswer>,
    asked: &Asked,
) -> IonResult<Option<PresetWriteResult>> {
    Ok(
        match option_guard::admission(root, config, confirmed, answer, asked)? {
            Admission::Allowed(_) => None,
            Admission::ConfirmNonloopback => Some(confirm_result()),
            Admission::ConfirmOptions(question) => Some(PresetWriteResult::Options(
                OptionsConfirmation::ConfirmOptions(question),
            )),
        },
    )
}

fn record_confirmation(preset: &mut Preset, confirmed: bool) {
    if !crate::net::is_loopback(&preset.host) && confirmed {
        preset.nonloopback_confirmed_at = Some(chrono::Utc::now().to_rfc3339());
        preset.nonloopback_confirmed_host = Some(preset.host.clone());
    } else {
        preset.nonloopback_confirmed_at = None;
        preset.nonloopback_confirmed_host = None;
    }
}

fn create_preset_at(
    root: &DataRoot,
    location: impl FnOnce() -> IonResult<(PathBuf, bool)>,
    mut preset: Preset,
    confirmed: bool,
    asked: &Asked,
    gate: impl FnOnce(&crate::commands::server::ServerConfig) -> IonResult<Option<Decision>>,
) -> IonResult<PresetWriteResult> {
    let config = preset.server_config();
    if let Some(question) = save_question(root, &config, confirmed, None, asked)? {
        return Ok(question);
    }
    if let Some(decision) = gate(&preset.server_config())? {
        return Ok(PresetWriteResult::Refused(PresetRefusal::Refused {
            decision,
        }));
    }
    record_confirmation(&mut preset, confirmed);
    let needs = option_guard::needs_of(root, &config).unwrap_or_default();
    preset.options_confirmed =
        option_guard::saved_answer(None, &Default::default(), &config.host, &needs);
    mutate_store(root, location, |store| {
        store.presets.push(preset.clone());
        // First preset created becomes default automatically.
        if store.default_id.is_none() {
            store.default_id = Some(preset.id.clone());
        }
        Ok(PresetWriteResult::Saved(Box::new(preset)))
    })
}

#[allow(clippy::too_many_arguments)]
fn update_preset_at(
    root: &DataRoot,
    location: impl Fn() -> IonResult<(PathBuf, bool)>,
    id: String,
    name: String,
    config: crate::commands::server::ServerConfig,
    extensions: Option<ExtensionValues>,
    confirmed: bool,
    asked: &Asked,
    gate: impl FnOnce(&crate::commands::server::ServerConfig) -> IonResult<Option<Decision>>,
) -> IonResult<PresetWriteResult> {
    // A setup that is gone, or a file that cannot be read, fails below.
    let before = location()
        .and_then(|(path, allow_missing)| load_store_at(&path, allow_missing))
        .ok()
        .and_then(|store| store.presets.into_iter().find(|p| p.id == id));
    let answer = before.as_ref().and_then(|p| p.options_confirmed.as_ref());
    if let Some(question) = save_question(root, &config, confirmed, answer, asked)? {
        return Ok(question);
    }
    let needs_of = |config: &ServerConfig| option_guard::needs_of(root, config).unwrap_or_default();
    let needs = needs_of(&config);
    let replaced = before
        .as_ref()
        .map(|before| needs_of(&before.server_config()))
        .unwrap_or_default();
    let mut checked = config.clone();
    if let Some(values) = &extensions {
        checked.extensions = values.clone();
    }
    if let Some(decision) = gate(&checked)? {
        return Ok(PresetWriteResult::Refused(PresetRefusal::Refused {
            decision,
        }));
    }
    mutate_store(root, location, |store| {
        let p = store
            .presets
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| preset_not_found(&id))?;
        p.name = name;
        p.model_path = config.model_path;
        p.host = config.host;
        p.port = config.port;
        p.ctx_size = config.ctx_size;
        p.n_gpu_layers = config.n_gpu_layers;
        p.threads = config.threads;
        p.advanced = config.advanced;
        p.extra_args = non_empty(config.extra_args);
        if let Some(extensions) = extensions {
            p.extensions = extensions;
        }
        record_confirmation(p, confirmed);
        let answer = p.options_confirmed.take();
        p.options_confirmed =
            option_guard::saved_answer(answer.as_ref(), &replaced, &p.host, &needs);
        Ok(PresetWriteResult::Saved(Box::new(p.clone())))
    })
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct PresetStore {
    pub presets: Vec<Preset>,
    pub default_id: Option<String>,
    /// What the desktop app last started. A record this version cannot read
    /// loads as `None`, so it never fails the store's load.
    #[serde(
        default,
        deserialize_with = "lenient_last_used",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_used: Option<LastUsed>,
    /// Fields this version does not recognize, kept through every write.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

/// The launch options of a `ServerConfig`, without its model and address.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct LaunchOptions {
    #[serde(default)]
    pub ctx_size: Option<u32>,
    #[serde(default)]
    pub n_gpu_layers: Option<i32>,
    #[serde(default)]
    pub threads: Option<u32>,
    #[serde(default)]
    pub extra_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<Box<crate::engine::advanced::AdvancedOptions>>,
    /// Launch policy extension values, keyed by extension id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: ExtensionValues,
}

impl LaunchOptions {
    fn of(config: &ServerConfig) -> Self {
        Self {
            ctx_size: config.ctx_size,
            n_gpu_layers: config.n_gpu_layers,
            threads: config.threads,
            extra_args: config.extra_args.clone(),
            advanced: config.advanced.clone(),
            extensions: config.extensions.clone(),
        }
    }
}

/// The last configuration the desktop app started, and the options last
/// started with each model. The sign-in launcher never writes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastUsed {
    pub config: ServerConfig,
    /// The saved setup that was started, if any; it may name a deleted one.
    #[serde(default)]
    pub preset_id: Option<String>,
    /// Keyed by `model_path`.
    #[serde(default)]
    pub per_model: BTreeMap<String, LaunchOptions>,
}

fn lenient_last_used<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<LastUsed>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

// ========================================================================
// Storage helpers
// ========================================================================

fn store_location(root: &DataRoot) -> IonResult<(PathBuf, bool)> {
    if let Some(paths) = crate::paths::configured(root)? {
        return Ok((PathBuf::from(paths.presets_path), false));
    }
    let dir = root.config_dir()?;
    fs::create_dir_all(&dir).map_err(|error| IonError::io(&dir, error))?;
    Ok((dir.join("presets.json"), true))
}

fn read_store_bytes(path: &Path, allow_missing: bool) -> IonResult<Option<Vec<u8>>> {
    match crate::paths::read_store(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => {
            Ok(None)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(IonError::not_found(format!(
                "The configured presets file {} is missing. Reconnect its drive or restore the file.",
                path.display()
            )))
        }
        Err(error) => Err(IonError::io(path, error)),
    }
}

fn decode_store_at(path: &Path, contents: &[u8], allow_missing: bool) -> IonResult<PresetStore> {
    let contents = std::str::from_utf8(contents).map_err(|error| {
        IonError::io(
            path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, error),
        )
    })?;
    if contents.trim().is_empty() {
        return if allow_missing {
            Ok(PresetStore::default())
        } else {
            Err(IonError::internal(format!(
                "The configured presets file {} is empty. Restore it from a backup.",
                path.display()
            )))
        };
    }
    serde_json::from_str(contents).map_err(|e| {
        IonError::internal(format!(
            "Cannot read presets from {}: {e}. Correct the file or restore it from a backup.",
            path.display()
        ))
    })
}

/// A strict read with no writes or storage mutex acquisition. Callers taking
/// a multi-store snapshot hold the mutex across location selection and reads.
pub(crate) fn load_store_at(path: &Path, allow_missing: bool) -> IonResult<PresetStore> {
    let Some(contents) = read_store_bytes(path, allow_missing)? else {
        return Ok(PresetStore::default());
    };
    decode_store_at(path, &contents, allow_missing)
}

/// The caller holds the storage mutex for location selection and recovery.
fn load_store_recovering_at(
    path: &Path,
    allow_missing: bool,
    recovered: &mut bool,
) -> IonResult<PresetStore> {
    let Some(contents) = read_store_bytes(path, allow_missing)? else {
        return Ok(PresetStore::default());
    };
    if let Ok(store) = decode_store_at(path, &contents, allow_missing) {
        return Ok(store);
    }
    let replacement = encode_store_at(path, &PresetStore::default())?;
    crate::paths::recovery::recover_at(path, &contents, &replacement)?;
    *recovered = true;
    load_store_at(path, allow_missing)
}

fn encode_store_at(path: &Path, store: &PresetStore) -> IonResult<Vec<u8>> {
    serde_json::to_vec_pretty(store).map_err(|e| {
        IonError::internal(format!(
            "Cannot encode presets for {}: {e}. Restart ion and try again.",
            path.display()
        ))
    })
}

fn save_store_at(path: &Path, store: &PresetStore) -> IonResult<()> {
    crate::paths::atomic_write_store(path, &encode_store_at(path, store)?)
}

/// Runs `operation` under the storage mutex and `root`'s cross-process
/// presets lock, taken before the store location is resolved.
fn with_preset_storage<T>(
    root: &DataRoot,
    operation: impl FnOnce(&mut bool) -> IonResult<T>,
) -> IonResult<T> {
    let mut recovered = false;
    let result = {
        let _storage = crate::paths::storage_mutex().lock().map_err(|_| {
            IonError::internal("Preset storage is unavailable. Restart ion and try again.".into())
        })?;
        let _presets =
            crate::paths::store_lock::lock_store(root, crate::paths::store_lock::Store::Presets)?;
        operation(&mut recovered)
    };
    if recovered {
        crate::logging::event(
            tracing::Level::WARN,
            crate::logging::Component::Presets,
            "Recovered corrupt presets.",
            None,
        );
    }
    result
}

#[cfg(test)]
#[test]
fn recovery_records_a_static_presets_warning() {
    use crate::commands::models::test_dirs::TempDir;
    use crate::logging::tests::{test_events, test_logs};

    let temp = TempDir::new("fr13-presets-recovery");
    let logs = temp.path().join("logs");
    let _logs = test_logs(&logs);
    let presets = temp.path().join("presets-private-name.json");
    std::fs::write(&presets, b"{invalid private-presets-content").unwrap();
    let root = crate::paths::root_tests::fixed(temp.path());
    for _ in 0..2 {
        with_preset_storage(&root, |recovered| {
            load_store_recovering_at(&presets, false, recovered)
        })
        .unwrap();
    }
    let events = test_events(&logs);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["message"], "Recovered corrupt presets.");
    assert_eq!(events[0]["component"], "presets");
    assert!(!events[0].to_string().contains("private"));
}

fn mutate_store<T>(
    root: &DataRoot,
    location: impl FnOnce() -> IonResult<(PathBuf, bool)>,
    update: impl FnOnce(&mut PresetStore) -> IonResult<T>,
) -> IonResult<T> {
    with_preset_storage(root, |recovered| {
        let (path, allow_missing) = location()?;
        let mut store = load_store_recovering_at(&path, allow_missing, recovered)?;
        let result = update(&mut store)?;
        save_store_at(&path, &store)?;
        Ok(result)
    })
}

/// "Clear all presets": the presets and the default go, and `last_used`
/// stays without the setup it named.
fn clear_store_at(
    root: &DataRoot,
    location: impl FnOnce() -> IonResult<(PathBuf, bool)>,
) -> IonResult<()> {
    mutate_store(root, location, |store| {
        store.presets.clear();
        store.default_id = None;
        if let Some(last_used) = &mut store.last_used {
            last_used.preset_id = None;
        }
        Ok(())
    })
}

/// Records `config` as the last started configuration, and its options as
/// the ones last started with its model. Only the desktop app's start calls it.
pub(crate) fn record_last_used(
    root: &DataRoot,
    config: &ServerConfig,
    preset_id: Option<String>,
) -> IonResult<()> {
    record_last_used_at(root, || store_location(root), config, preset_id)
}

/// The record keeps no engine API key: the extra arguments of its config
/// and of every model's options lose `--api-key` with its value.
fn record_last_used_at(
    root: &DataRoot,
    location: impl FnOnce() -> IonResult<(PathBuf, bool)>,
    config: &ServerConfig,
    preset_id: Option<String>,
) -> IonResult<()> {
    mutate_store(root, location, |store| {
        let config = ServerConfig {
            extra_args: without_api_key(config.extra_args.clone()),
            ..config.clone()
        };
        let mut per_model = store
            .last_used
            .take()
            .map(|last| last.per_model)
            .unwrap_or_default();
        for options in per_model.values_mut() {
            options.extra_args = without_api_key(options.extra_args.take());
        }
        per_model.insert(config.model_path.clone(), LaunchOptions::of(&config));
        store.last_used = Some(LastUsed {
            config,
            preset_id,
            per_model,
        });
        Ok(())
    })
}

/// How `word` carries the engine API key, in every spelling llama.cpp reads
/// (`_` counts as `-` in a word that starts with `--`): `Some(true)` for the
/// option alone, `--api-key` or `--api_key`, whose value is the next word;
/// `Some(false)` for a word that holds the key itself, `--api-key=<key>` or a
/// key glued on, as in `--api-key<key>`; `None` for any other word.
/// `--api-key-file` and `--api_key_file`, alone or with `=<path>`, are `None`:
/// they name a file, not a key.
fn api_key_word(word: &str) -> Option<bool> {
    let read = word.strip_prefix("--")?.replace('_', "-");
    let name = read.split_once('=').map_or(read.as_str(), |(name, _)| name);
    if name == "api-key-file" {
        return None;
    }
    let rest = read.strip_prefix("api-key")?;
    Some(rest.is_empty())
}

/// `extra` without the engine API key: each word `api_key_word` names, and
/// the word after the option alone. Every other argument keeps its text,
/// quotes included, and its order. Text without a key is returned as it is,
/// and nothing left is `None`. Text the launch parser refuses is `None` too,
/// since it might hide a key.
fn without_api_key(extra: Option<String>) -> Option<String> {
    use crate::engine::arguments::{parse_extra_args, split_words};
    let text = extra?;
    let words = parse_extra_args(&text, "the last started configuration").ok()?;
    if !words.iter().any(|word| api_key_word(word).is_some()) {
        return Some(text);
    }
    // Each argument's own text: it ends at the first whitespace where the
    // text since its start splits, so not inside quotes or after a backslash.
    let mut pieces = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if !c.is_whitespace() {
            continue;
        }
        match split_words(&text[start..at]) {
            Some(split) if split.is_empty() => start = at + c.len_utf8(),
            Some(split) if split.len() == 1 => {
                pieces.push((&text[start..at], split.into_iter().next()?));
                start = at + c.len_utf8();
            }
            Some(_) => return None,
            None => {}
        }
    }
    if start < text.len() || pieces.iter().map(|(_, word)| word).ne(words.iter()) {
        return None;
    }
    let mut kept = Vec::new();
    let mut pieces = pieces.into_iter();
    while let Some((piece, word)) = pieces.next() {
        match api_key_word(&word) {
            Some(true) => {
                pieces.next();
            }
            Some(false) => {}
            None => kept.push(piece),
        }
    }
    Some(kept.join(" ")).filter(|kept| !kept.is_empty())
}

/// Keeps the answer given at a confirmed start of the setup `id`, which
/// turned on `launched`, with that setup (`option_guard::started_answer`).
pub(crate) fn record_started_options(
    root: &DataRoot,
    id: &str,
    started: &ServerConfig,
    launched: &crate::engine::risky_options::Needs,
) -> IonResult<()> {
    record_started_options_at(root, || store_location(root), id, started, launched)
}

fn record_started_options_at(
    root: &DataRoot,
    location: impl Fn() -> IonResult<(PathBuf, bool)>,
    id: &str,
    started: &ServerConfig,
    launched: &crate::engine::risky_options::Needs,
) -> IonResult<()> {
    let (path, allow_missing) = location()?;
    let store = load_store_at(&path, allow_missing)?;
    // A setup deleted meanwhile keeps no answer.
    let Some(preset) = store.presets.iter().find(|preset| preset.id == id) else {
        return Ok(());
    };
    let needs_of = |config: &ServerConfig| option_guard::needs_of(root, config).unwrap_or_default();
    let saved = needs_of(&preset.server_config());
    let started_needs = needs_of(started);
    let answer =
        option_guard::started_answer(preset, &started.host, launched, &started_needs, &saved);
    let (Some(answer), host) = (answer, &preset.host) else {
        return Ok(());
    };
    mutate_store(root, location, |store| {
        if let Some(preset) = store.presets.iter_mut().find(|p| p.id == id) {
            if &preset.host == host {
                preset.options_confirmed = Some(answer);
            }
        }
        Ok(())
    })
}

fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("p{nanos}")
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ========================================================================
// Commands
// ========================================================================

pub async fn list_presets(state: crate::state::AppState) -> IonResult<PresetStore> {
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || list_presets_recovering_sync(&root))
        .await
        .map_err(|e| {
            IonError::internal(format!(
                "Preset read stopped: {e}. Restart ion and try again."
            ))
        })?
}

fn list_presets_recovering_sync(root: &DataRoot) -> IonResult<PresetStore> {
    with_preset_storage(root, |recovered| {
        let (path, allow_missing) = store_location(root)?;
        load_store_recovering_at(&path, allow_missing, recovered)
    })
}

/// Unattended startup and diagnostics only read the preset store.
pub(crate) fn list_presets_readonly(root: &DataRoot) -> IonResult<PresetStore> {
    if let Some(paths) = crate::paths::configured(root)? {
        load_store_at(Path::new(&paths.presets_path), false)
    } else {
        load_store_at(&root.config_dir()?.join("presets.json"), true)
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn create_preset(
    state: crate::state::AppState,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
    advanced: Option<Box<crate::engine::advanced::AdvancedOptions>>,
    extensions: Option<ExtensionValues>,
    confirmed: Option<bool>,
) -> IonResult<PresetWriteResult> {
    let handle = tokio::runtime::Handle::current();
    let ext = state.extensions.clone();
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || {
        let preset = Preset {
            id: new_id(),
            name,
            model_path,
            host,
            port,
            created_at: now_secs(),
            ctx_size,
            n_gpu_layers,
            threads,
            advanced,
            extra_args: non_empty(extra_args),
            nonloopback_confirmed_at: None,
            nonloopback_confirmed_host: None,
            options_confirmed: None,
            extensions: extensions.unwrap_or_default(),
            other: Default::default(),
        };
        create_preset_at(
            &root,
            || store_location(&root),
            preset,
            confirmed.unwrap_or(false),
            &state.asked,
            |config| crate::commands::server::save_gate(&handle, &ext, &root, config),
        )
    })
    .await
    .map_err(|e| {
        IonError::internal(format!(
            "Preset creation stopped: {e}. Restart ion and check your presets before retrying."
        ))
    })?
}

#[allow(clippy::too_many_arguments)]
pub async fn update_preset(
    state: crate::state::AppState,
    id: String,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
    advanced: Option<Box<crate::engine::advanced::AdvancedOptions>>,
    extensions: Option<ExtensionValues>,
    confirmed: Option<bool>,
) -> IonResult<PresetWriteResult> {
    let handle = tokio::runtime::Handle::current();
    let ext = state.extensions.clone();
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || {
        let config = crate::commands::server::ServerConfig {
            preset_id: None,
            model_path,
            host,
            port,
            ctx_size,
            n_gpu_layers,
            threads,
            extra_args,
            advanced,
            extensions: ExtensionValues::new(),
        };
        update_preset_at(
            &root,
            || store_location(&root),
            id,
            name,
            config,
            extensions,
            confirmed.unwrap_or(false),
            &state.asked,
            |config| crate::commands::server::save_gate(&handle, &ext, &root, config),
        )
    })
    .await
    .map_err(|e| {
        IonError::internal(format!(
            "Preset update stopped: {e}. Restart ion and check your presets before retrying."
        ))
    })?
}

pub async fn delete_preset(
    state: crate::state::AppState,
    id: String,
    autostart: Option<removal::AutostartAnswer>,
) -> IonResult<removal::PresetRemoval> {
    removal::remove(&state, removal::Target::One(&id), autostart).await
}

/// Deletes preset `id`; `last_used` stays as it is, even when it names `id`.
/// `rebound` is the preset auto-start was just bound to in its place: it must
/// still be there, and it becomes the default when `id` was.
fn delete_preset_at(
    root: &DataRoot,
    location: impl FnOnce() -> IonResult<(PathBuf, bool)>,
    id: &str,
    rebound: Option<&str>,
) -> IonResult<()> {
    mutate_store(root, location, |store| {
        if let Some(rebound) = rebound {
            if !store.presets.iter().any(|p| p.id == rebound) {
                return Err(preset_not_found(rebound));
            }
        }
        store.presets.retain(|p| p.id != id);
        if store.default_id.as_deref() == Some(id) {
            store.default_id = rebound
                .map(str::to_owned)
                .or_else(|| store.presets.first().map(|p| p.id.clone()));
        }
        Ok(())
    })
}

/// What saving a default did to the installed auto-start.
#[derive(Debug, Serialize)]
pub struct DefaultPresetSaved {
    /// Auto-start now launches the new default.
    pub rebound: bool,
    /// Why an installed auto-start is not bound to the new default.
    pub note: Option<String>,
}

/// What `set_default_preset` answers: the default was saved, or the setup
/// turns on options nobody has confirmed, so auto-start could not start it.
/// Then nothing is written; saving the setup asks and keeps the answer.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum DefaultPresetResult {
    Saved(DefaultPresetSaved),
    Options(OptionsConfirmation),
}

/// `installed` is true when auto-start is installed for a different preset, so a
/// re-bind was tried. `rebind` is its outcome.
pub(crate) fn default_saved_note(
    installed: bool,
    rebind: Result<(), String>,
) -> DefaultPresetSaved {
    match (installed, rebind) {
        (false, _) => DefaultPresetSaved { rebound: false, note: None },
        (true, Ok(())) => DefaultPresetSaved { rebound: true, note: None },
        (true, Err(reason)) => DefaultPresetSaved {
            rebound: false,
            note: Some(format!(
                "Auto-start is not bound to the new default. {reason} When that is fixed, choose Re-bind to default in Settings → Auto-start on login."
            )),
        },
    }
}

/// The note for a re-bind that was tried: `Ok(false)` means no auto-start
/// job is registered (a binding file can outlive it), so there is no
/// previous default to report.
pub(crate) fn rebind_outcome_note(outcome: Result<bool, String>) -> DefaultPresetSaved {
    match outcome {
        Ok(rebound) => default_saved_note(rebound, Ok(())),
        Err(reason) => default_saved_note(true, Err(reason)),
    }
}

enum RebindGate {
    Skip(DefaultPresetSaved),
    Rebind,
}

/// Only an installed auto-start bound to another preset needs a re-bind. A
/// lookup that fails is reported, because auto-start may still launch the old one.
fn rebind_gate(bound: IonResult<Option<String>>, new_id: &str) -> RebindGate {
    match bound {
        Ok(None) => RebindGate::Skip(default_saved_note(false, Ok(()))),
        Ok(Some(b)) if b == new_id => RebindGate::Skip(default_saved_note(false, Ok(()))),
        Ok(Some(_)) => RebindGate::Rebind,
        Err(e) => RebindGate::Skip(default_saved_note(
            true,
            Err(format!(
                "ion could not check the installed auto-start: {}",
                e.detail()
            )),
        )),
    }
}

pub async fn set_default_preset(
    state: crate::state::AppState,
    id: Option<String>,
) -> IonResult<DefaultPresetResult> {
    let _binding = removal::AUTOSTART_PRESET.lock().await;
    if let Some(id) = id.clone() {
        let root = state.data_root.clone();
        let question = tokio::task::spawn_blocking(move || {
            let store = list_presets_recovering_sync(&root)?;
            let Some(preset) = store.presets.iter().find(|preset| preset.id == id) else {
                return Err(preset_not_found(&id));
            };
            let needs = option_guard::unanswered(&root, preset)?;
            Ok(needs.map(|needs| option_guard::question(&preset.server_config(), &needs)))
        })
        .await
        .map_err(|e| {
            IonError::internal(format!("Default preset check stopped: {e}. Try again."))
        })??;
        if let Some(question) = question {
            return Ok(DefaultPresetResult::Options(
                OptionsConfirmation::ConfirmOptions(question),
            ));
        }
    }
    save_default_preset(&state, id)
        .await
        .map(DefaultPresetResult::Saved)
}

/// The caller holds `AUTOSTART_PRESET`.
async fn save_default_preset(
    state: &crate::state::AppState,
    id: Option<String>,
) -> IonResult<DefaultPresetSaved> {
    let root = state.data_root.clone();
    let preset = tokio::task::spawn_blocking(move || {
        mutate_store(&root, || store_location(&root), |store| {
            if let Some(ref target_id) = id {
                if !store.presets.iter().any(|p| &p.id == target_id) {
                    return Err(preset_not_found(target_id));
                }
            }
            let preset = id
                .as_ref()
                .and_then(|target| store.presets.iter().find(|p| &p.id == target).cloned());
            store.default_id = id;
            Ok(preset)
        })
    })
    .await
    .map_err(|e| IonError::internal(format!("Default preset update stopped: {e}. Restart ion and check your default preset before retrying.")))??;
    // A cleared default never re-binds.
    let Some(preset) = preset else {
        return Ok(default_saved_note(false, Ok(())));
    };
    let root = state.data_root.clone();
    let bound = tokio::task::spawn_blocking(move || {
        crate::commands::settings::autostart_bound_preset_id(&root)
    })
    .await
    .map_err(|e| IonError::internal(format!("Auto-start lookup stopped: {e}.")))?;
    match rebind_gate(bound, &preset.id) {
        RebindGate::Skip(saved) => return Ok(saved),
        RebindGate::Rebind => {}
    }
    let check_root = state.data_root.clone();
    let check_preset = preset.clone();
    let checked = tokio::task::spawn_blocking(move || {
        crate::net::validate_preset_for_autostart(
            &check_root,
            &check_preset,
            &check_preset.server_config(),
        )
    })
    .await
    .map_err(|e| IonError::internal(format!("Auto-start check stopped: {e}.")))?;
    let outcome = match checked {
        Ok(()) => crate::commands::settings::rebind_autostart_impl(state, &preset)
            .await
            .map_err(|e| e.detail()),
        Err(e) => Err(e.detail()),
    };
    Ok(rebind_outcome_note(outcome))
}

fn preset_not_found(id: &str) -> IonError {
    IonError::not_found(format!(
        "Preset {id} was not found. Refresh your presets and choose an existing preset."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn fixture(host: &str) -> Preset {
        serde_json::from_value(serde_json::json!({
            "id":"fixture", "name":"fixture", "model_path":"missing.gguf",
            "host":host, "port":8080, "created_at":0
        }))
        .unwrap()
    }

    #[test]
    fn default_saved_note_explains_a_rebind_that_waits() {
        let none = default_saved_note(false, Ok(()));
        assert!(!none.rebound && none.note.is_none());
        let done = default_saved_note(true, Ok(()));
        assert!(done.rebound && done.note.is_none());
        let waits = default_saved_note(true, Err("The auto-start task is running.".into()));
        assert!(!waits.rebound);
        let note = waits.note.unwrap();
        assert!(note.contains("The auto-start task is running."));
        // The retry is a control that exists: Settings' re-bind action, not
        // choosing the already-saved default again.
        assert!(
            note.contains("Re-bind to default") && note.contains("Settings"),
            "{note}"
        );
        assert!(!note.contains("choose the default again") && !note.contains("applies after"));
    }

    #[test]
    fn a_binding_without_an_installed_job_is_no_previous_default() {
        let quiet = rebind_outcome_note(Ok(false));
        assert!(!quiet.rebound && quiet.note.is_none());
        let done = rebind_outcome_note(Ok(true));
        assert!(done.rebound && done.note.is_none());
        let waits = rebind_outcome_note(Err("busy".into()));
        assert!(!waits.rebound && waits.note.unwrap().contains("busy"));
    }

    #[test]
    fn rebind_gate_reports_a_failed_lookup_and_skips_the_quiet_cases() {
        let skip = |g: RebindGate| match g {
            RebindGate::Skip(s) => s,
            RebindGate::Rebind => panic!("expected skip"),
        };
        assert!(skip(rebind_gate(Ok(None), "a")).note.is_none());
        assert!(skip(rebind_gate(Ok(Some("a".into())), "a")).note.is_none());
        assert!(matches!(
            rebind_gate(Ok(Some("b".into())), "a"),
            RebindGate::Rebind
        ));
        let failed = skip(rebind_gate(
            Err(IonError::internal("unreadable binding".into())),
            "a",
        ));
        assert!(!failed.rebound);
        assert!(failed.note.unwrap().contains("unreadable binding"));
    }

    #[test]
    fn a_saved_preset_lands_under_a_fixed_root() {
        let (dir, root) = crate::paths::root_tests::temp_root("root-preset");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let root = &state.data_root;
        create_preset_at(
            root,
            || store_location(root),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(list_presets_readonly(root).unwrap().presets.len(), 1);
        assert_eq!(
            crate::paths::root_tests::files(dir.path()),
            ["config/presets.json", "config/presets.lock"]
        );
    }

    #[test]
    fn the_last_used_record_lands_under_a_fixed_root() {
        let (dir, root) = crate::paths::root_tests::temp_root("root-last-used");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        record_last_used(
            &state.data_root,
            &fixture("127.0.0.1").server_config(),
            Some("fixture".into()),
        )
        .unwrap();
        let store = list_presets_readonly(&state.data_root).unwrap();
        assert_eq!(
            store.last_used.and_then(|last| last.preset_id).as_deref(),
            Some("fixture")
        );
        assert_eq!(
            crate::paths::root_tests::files(dir.path()),
            ["config/presets.json", "config/presets.lock"]
        );
    }

    #[test]
    fn fr10_store_missing_preset_update() {
        let dir = TempDir::new("preset-missing-update");
        let path = dir.path().join("presets.json");
        let before = br#"{"presets":[],"default_id":null,"future":true}"#;
        fs::write(&path, before).unwrap();
        let root = crate::paths::root_tests::fixed(dir.path());
        let error = update_preset_at(
            &root,
            at(&path),
            "deleted".into(),
            "New name".into(),
            fixture("127.0.0.1").server_config(),
            None,
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .err()
        .unwrap();
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "not_found");
        assert_eq!(payload["error"]["retryable"], false);
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn typed_controls_survive_preset_and_per_model_roundtrips() {
        let mut preset = fixture("127.0.0.1");
        let values = serde_json::json!({"batch_size": 1024, "temperature": 0.5, "model_alias": "short", "reasoning": "off", "reasoning_budget": 0, "spec_type": "ngram-mod", "mmproj": "/m/mmproj.gguf"});
        preset.advanced = Some(serde_json::from_value(values.clone()).unwrap());
        let saved = serde_json::to_vec(&preset).unwrap();
        let restored: Preset = serde_json::from_slice(&saved).unwrap();
        let config = restored.server_config();
        assert_eq!(serde_json::to_value(&config.advanced).unwrap(), values);
        let per_model = serde_json::to_value(LaunchOptions::of(&config)).unwrap();
        assert_eq!(per_model["advanced"], values);
    }

    /// Create and update ask once, write nothing before the answer, and keep it
    /// with the setup; a changed temperature or port keeps it too.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_setup_with_such_options_is_saved_only_with_the_answer() {
        let (_dir, root) = crate::paths::root_tests::temp_root("preset-options");
        let asked = Asked::default();
        let mut preset = fixture("127.0.0.1");
        preset.extra_args = Some("--tools get_datetime".into());
        let stored = || list_presets_readonly(&root).unwrap().presets;
        let asks = |result: &PresetWriteResult| {
            let shown = serde_json::to_value(result).unwrap();
            shown["status"] == "confirm_options"
        };
        let create = |confirmed| {
            let location = || store_location(&root);
            create_preset_at(&root, location, preset.clone(), confirmed, &asked, |_| {
                Ok(None)
            })
            .unwrap()
        };
        assert!(asks(&create(true)), "confirmed before it was asked");
        assert!(stored().is_empty());
        assert!(!asks(&create(true)));
        let answer = stored()[0].options_confirmed.clone().unwrap();
        assert_eq!(answer.host, "127.0.0.1");
        assert!(answer.grants.contains("--tools=get_datetime"));

        let update = |extra: &str, host: &str, confirmed| {
            let mut config = preset.server_config();
            (config.extra_args, config.host) = (Some(extra.into()), host.into());
            config.port = 8081;
            update_preset_at(
                &root,
                || store_location(&root),
                "fixture".into(),
                "Name".into(),
                config,
                None,
                confirmed,
                &asked,
                |_| Ok(None),
            )
            .unwrap()
        };
        assert!(!asks(&update(
            "--tools get_datetime --temp 1",
            "127.0.0.1",
            false
        )));
        assert_eq!(stored()[0].options_confirmed, Some(answer.clone()));
        let more = "--tools get_datetime,read_file";
        assert!(asks(&update(more, "127.0.0.1", false)));
        assert_eq!(stored()[0].options_confirmed, Some(answer));
        assert!(!asks(&update(more, "127.0.0.1", true)));
        let grants = stored()[0].options_confirmed.clone().unwrap().grants;
        assert!(grants.contains("--tools=read_file"));
        assert!(asks(&update(more, "localhost", false)), "another host");
        assert!(!asks(&update("", "127.0.0.1", false)));
        assert_eq!(stored()[0].options_confirmed, None);
        assert!(asks(&update(more, "127.0.0.1", false)), "no longer kept");
    }

    /// The default is what auto-start starts, so it needs the answer.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn a_setup_without_the_answer_does_not_become_the_default() {
        let (_dir, root) = crate::paths::root_tests::temp_root("default-options");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let root = &state.data_root;
        let add = |id: &str, extra: &str| {
            let mut preset = fixture("127.0.0.1");
            (preset.id, preset.extra_args) = (id.into(), Some(extra.into()));
            mutate_store(
                root,
                || store_location(root),
                |store| {
                    store.presets.push(preset);
                    Ok(())
                },
            )
            .unwrap();
        };
        add("plain", "--temp 1");
        add("tools", "--tools get_datetime");
        let default = || list_presets_readonly(root).unwrap().default_id;
        let set = |id: &str| set_default_preset(state.clone(), Some(id.into()));
        assert!(matches!(
            set("plain").await.unwrap(),
            DefaultPresetResult::Saved(_)
        ));
        let DefaultPresetResult::Options(OptionsConfirmation::ConfirmOptions(question)) =
            set("tools").await.unwrap()
        else {
            panic!("the default was saved without the answer")
        };
        assert_eq!(question.options[0].option, "--tools");
        assert_eq!(default().as_deref(), Some("plain"));
        // A confirmed start of the setup gives it.
        let started = fixture_with(root, "tools").server_config();
        let needs = option_guard::needs_of(root, &started).unwrap();
        record_started_options(root, "tools", &started, &needs).unwrap();
        assert!(fixture_with(root, "plain").options_confirmed.is_none());
        assert!(matches!(
            set("tools").await.unwrap(),
            DefaultPresetResult::Saved(_)
        ));
        assert_eq!(default().as_deref(), Some("tools"));
        // Without a preset of that id there is nothing to keep it with.
        record_started_options(root, "gone", &started, &needs).unwrap();
        // What Settings turn on and the setup switches off again needs none.
        let dir = crate::commands::models::test_dirs::TempDir::new("default-off");
        let engine = crate::engine::llamacpp::plant_b12110(dir.path());
        let settings = serde_json::json!({ "llama_server_path": engine, "extra_args": "--agent" });
        fs::write(
            root.config_dir().unwrap().join("settings.json"),
            settings.to_string(),
        )
        .unwrap();
        add("off", "--metrics --no-agent");
        assert!(matches!(
            set("off").await.unwrap(),
            DefaultPresetResult::Saved(_)
        ));
        assert!(matches!(
            set("plain").await.unwrap(),
            DefaultPresetResult::Options(_)
        ));
    }

    #[cfg(not(target_os = "macos"))]
    fn fixture_with(root: &DataRoot, id: &str) -> Preset {
        let store = list_presets_readonly(root).unwrap();
        store.presets.into_iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn first_remote_create_and_update_do_not_touch_the_store() {
        let dir = TempDir::new("preset-bind-refusal");
        let path = dir.path().join("presets.json");
        let location = || Ok((path.clone(), true));
        let root = crate::paths::root_tests::fixed(dir.path());
        let result = create_preset_at(
            &root,
            location,
            fixture("0.0.0.0"),
            false,
            &Asked::default(),
            |_| Ok(None),
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            serde_json::to_value(result.unwrap()).unwrap(),
            serde_json::json!({"status":"confirm_nonloopback"})
        );
        #[cfg(target_os = "macos")]
        assert!(result.is_err());
        assert!(!path.exists());

        create_preset_at(
            &root,
            location,
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        let before = fs::read(&path).unwrap();
        let result = update_preset_at(
            &root,
            location,
            "fixture".into(),
            "changed".into(),
            fixture("0.0.0.0").server_config(),
            None,
            false,
            &Asked::default(),
            |_| Ok(None),
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            serde_json::to_value(result.unwrap()).unwrap(),
            serde_json::json!({"status":"confirm_nonloopback"})
        );
        #[cfg(target_os = "macos")]
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            load_store_at(&path, false).unwrap().presets[0].host,
            "127.0.0.1"
        );
    }

    #[test]
    fn a_blocking_decision_leaves_the_store_untouched() {
        let dir = TempDir::new("preset-gate");
        let path = dir.path().join("presets.json");
        let loc = || Ok((path.clone(), true));
        let root = crate::paths::root_tests::fixed(dir.path());
        let block = |_: &crate::commands::server::ServerConfig| {
            Ok(Some(
                Decision::refuse("Refused by policy: example.").blocking_save(),
            ))
        };
        assert_eq!(
            serde_json::to_value(
                create_preset_at(
                    &root,
                    loc,
                    fixture("127.0.0.1"),
                    false,
                    &Asked::default(),
                    block
                )
                .unwrap()
            )
            .unwrap()["status"],
            "refused"
        );
        assert!(!path.exists());
        assert!(matches!(
            create_preset_at(
                &root,
                loc,
                fixture("127.0.0.1"),
                false,
                &Asked::default(),
                |_| Ok(None)
            )
            .unwrap(),
            PresetWriteResult::Saved(_)
        ));
        let bytes = fs::read(&path).unwrap();
        let refused = update_preset_at(
            &root,
            loc,
            "fixture".into(),
            "n".into(),
            fixture("127.0.0.1").server_config(),
            None,
            false,
            &Asked::default(),
            block,
        )
        .unwrap();
        assert!(
            matches!(refused, PresetWriteResult::Refused(_)) && fs::read(&path).unwrap() == bytes
        );
        let sent: ExtensionValues = [(
            "example.policy".to_string(),
            serde_json::json!({"flavor": "plain"}),
        )]
        .into();
        let sees_sent = |c: &crate::commands::server::ServerConfig| {
            assert_eq!(c.extensions, sent, "the gate checks the values being saved");
            Ok(None)
        };
        assert!(matches!(
            update_preset_at(
                &root,
                loc,
                "fixture".into(),
                "n".into(),
                fixture("127.0.0.1").server_config(),
                Some(sent.clone()),
                false,
                &Asked::default(),
                sees_sent
            )
            .unwrap(),
            PresetWriteResult::Saved(_)
        ));
        assert_eq!(
            serde_json::to_string(&PresetWriteResult::Refused(PresetRefusal::Refused {
                decision: Decision::refuse("No.")
            }))
            .unwrap(),
            r#"{"status":"refused","decision":{"outcome":"refuse","transient":false,"blocks_save":false,"headline":"No.","findings":[],"actions":[],"working":[]}}"#
        );
    }

    #[test]
    fn preset_writes_keep_unknown_fields_and_extension_values() {
        let dir = TempDir::new("preset-keep");
        let path = dir.path().join("presets.json");
        fs::write(&path, r#"{"presets":[{"id":"a","name":"A","model_path":"/m/a.gguf","host":"127.0.0.1","port":8080,"created_at":1,"future_field":{"x":1},"extensions":{"example.policy":{"flavor":"plain"}}},{"id":"b","name":"B","model_path":"/m/b.gguf","host":"127.0.0.1","port":8081,"created_at":2,"other_future":[1]}],"default_id":"a","future_top":true}"#).unwrap();
        let loc = || Ok((path.clone(), false));
        let root = crate::paths::root_tests::fixed(dir.path());
        let read =
            || serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap();
        let config = fixture("127.0.0.1").server_config();
        update_preset_at(
            &root,
            loc,
            "a".into(),
            "A2".into(),
            config.clone(),
            None,
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        mutate_store(&root, loc, |store| {
            store.default_id = Some("b".into());
            Ok(())
        })
        .unwrap();
        let saved = read();
        assert_eq!(
            (
                saved["presets"][0]["name"].as_str(),
                saved["presets"][0]["future_field"]["x"].as_i64()
            ),
            (Some("A2"), Some(1))
        );
        assert_eq!(
            saved["presets"][0]["extensions"]["example.policy"]["flavor"],
            "plain"
        );
        assert_eq!(
            (
                saved["presets"][1]["other_future"][0].as_i64(),
                saved["future_top"].as_bool()
            ),
            (Some(1), Some(true))
        );
        let replaced: ExtensionValues = [(
            "example.policy".to_string(),
            serde_json::json!({"flavor": "fancy"}),
        )]
        .into();
        update_preset_at(
            &root,
            loc,
            "a".into(),
            "A2".into(),
            config,
            Some(replaced),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(
            read()["presets"][0]["extensions"]["example.policy"]["flavor"],
            "fancy"
        );
    }

    fn config_for(model: &str, extra: serde_json::Value) -> ServerConfig {
        let mut value = serde_json::json!({"model_path": model, "host": "127.0.0.1", "port": 8080});
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    /// The store at `path`, created when missing.
    fn at(path: &Path) -> impl Fn() -> IonResult<(PathBuf, bool)> + '_ {
        move || Ok((path.to_path_buf(), true))
    }

    #[test]
    fn last_used_records_config_and_per_model_options() {
        let dir = TempDir::new("last-used");
        let path = dir.path().join("presets.json");
        let a = config_for("a.gguf", serde_json::json!({"ctx_size": 8192}));
        let b = config_for("b.gguf", serde_json::json!({"threads": 4}));
        let root = crate::paths::root_tests::fixed(dir.path());
        record_last_used_at(&root, at(&path), &a, None).unwrap();
        record_last_used_at(&root, at(&path), &b, Some("p1".into())).unwrap();
        let last = load_store_at(&path, true).unwrap().last_used.unwrap();
        assert_eq!(last.config.model_path, "b.gguf");
        assert_eq!(last.preset_id.as_deref(), Some("p1"));
        assert_eq!(last.per_model["a.gguf"].ctx_size, Some(8192));
        assert_eq!(last.per_model["b.gguf"].threads, Some(4));
    }

    #[test]
    fn fr11_preset_clear_preserves_last_used_and_future_metadata() {
        let dir = TempDir::new("last-used-keep");
        let path = dir.path().join("presets.json");
        let future = serde_json::json!({"display": {"order": ["first", 5]}});
        std::fs::write(
            &path,
            serde_json::json!({
                "presets": [],
                "default_id": null,
                "future": future,
            })
            .to_string(),
        )
        .unwrap();
        assert!(
            load_store_at(&path, false).unwrap().last_used.is_none(),
            "an old file loads"
        );
        let root = crate::paths::root_tests::fixed(dir.path());
        record_last_used_at(
            &root,
            at(&path),
            &config_for("a.gguf", serde_json::json!({})),
            Some("fixture".into()),
        )
        .unwrap();
        create_preset_at(
            &crate::paths::root_tests::fixed(dir.path()),
            || Ok((path.clone(), true)),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert!(
            load_store_at(&path, false).unwrap().last_used.is_some(),
            "a preset create keeps it"
        );
        clear_store_at(&root, || Ok((path.clone(), true))).unwrap();
        let store = load_store_at(&path, false).unwrap();
        assert!(store.presets.is_empty());
        let last = store.last_used.expect("Clear all presets keeps the record");
        assert_eq!(last.preset_id, None, "but forgets the cleared setup");
        assert!(store.default_id.is_none());
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["future"], future);
        assert!(crate::paths::recovery::archives_at(&path)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn deleting_one_preset_keeps_last_used() {
        let dir = TempDir::new("last-used-delete");
        let path = dir.path().join("presets.json");
        create_preset_at(
            &crate::paths::root_tests::fixed(dir.path()),
            at(&path),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        let root = crate::paths::root_tests::fixed(dir.path());
        record_last_used_at(
            &root,
            at(&path),
            &config_for("a.gguf", serde_json::json!({"ctx_size": 4096})),
            Some("fixture".into()),
        )
        .unwrap();
        delete_preset_at(&root, at(&path), "fixture", None).unwrap();
        let store = load_store_at(&path, false).unwrap();
        assert!(
            store.presets.is_empty() && store.default_id.is_none(),
            "the preset is gone"
        );
        let last = store.last_used.expect("deleting a preset keeps the record");
        assert_eq!(last.config.model_path, "a.gguf");
        assert_eq!(
            last.preset_id.as_deref(),
            Some("fixture"),
            "Home ignores an id that names no preset"
        );
        assert_eq!(last.per_model["a.gguf"].ctx_size, Some(4096));
    }

    #[test]
    fn last_used_drops_the_api_key_and_keeps_every_other_argument() {
        let kept =
            r#"--chat-template-kwargs '{"enable_thinking":false}' --api-key-file "/k/engine key""#;
        for (extra, recorded) in [
            (
                "--alias x --api-key sk-one --ctx-shift".to_string(),
                Some("--alias x --ctx-shift".to_string()),
            ),
            (format!("--api-key=sk-two {kept}"), Some(kept.to_string())),
            (
                format!("{kept} --api-key \"sk three\" -c 4"),
                Some(format!("{kept} -c 4")),
            ),
            ("-c 4 --api-key".to_string(), Some("-c 4".to_string())),
            ("--api-key sk-four".to_string(), None),
            ("--api-key=sk-five --api-key sk-six".to_string(), None),
            // Every other spelling llama.cpp reads: the underscore, `=` and a glued value.
            (
                "--alias x --api_key sk-seven -c 4".to_string(),
                Some("--alias x -c 4".to_string()),
            ),
            (
                "--api_key=sk-eight -c 4".to_string(),
                Some("-c 4".to_string()),
            ),
            (
                "-c 4 --api-keysk-nine".to_string(),
                Some("-c 4".to_string()),
            ),
            ("--api_keysk-ten -c 4".to_string(), Some("-c 4".to_string())),
            ("--api-keysk=eleven".to_string(), None),
            // The key file options hold a path, not a key, in every spelling.
            (
                "--api_key_file /k --api_key sk-twelve".to_string(),
                Some("--api_key_file /k".to_string()),
            ),
            (
                "--api-key-file=/k --api-key=sk-thirteen".to_string(),
                Some("--api-key-file=/k".to_string()),
            ),
            (
                "--api_key_file=/k --api-keysk-fourteen".to_string(),
                Some("--api_key_file=/k".to_string()),
            ),
        ] {
            assert_eq!(without_api_key(Some(extra.clone())), recorded, "{extra}");
        }
        for unchanged in [
            None,
            Some(String::new()),
            Some(format!("  --alias  'a b'   {kept} ")),
            Some("--api_key_file /k  --api-key-file=/j".to_string()),
        ] {
            assert_eq!(
                without_api_key(unchanged.clone()),
                unchanged,
                "a config without a key is unchanged"
            );
        }

        let dir = TempDir::new("last-used-key");
        let path = dir.path().join("presets.json");
        // A model's options recorded before keys were dropped.
        fs::write(&path, r#"{"presets":[],"default_id":null,"last_used":{"config":{"model_path":"old.gguf","host":"127.0.0.1","port":8080,"extra_args":"--api-key sk-old -c 2"},"preset_id":null,"per_model":{"old.gguf":{"extra_args":"--api-key sk-old -c 2"}}}}"#).unwrap();
        let started = config_for(
            "a.gguf",
            serde_json::json!({"extra_args": format!("--alias x --api-key=sk-new {kept}")}),
        );
        record_last_used_at(
            &crate::paths::root_tests::fixed(dir.path()),
            at(&path),
            &started,
            None,
        )
        .unwrap();
        let last = load_store_at(&path, false).unwrap().last_used.unwrap();
        let expected = format!("--alias x {kept}");
        assert_eq!(last.config.extra_args.as_deref(), Some(expected.as_str()));
        assert_eq!(
            last.per_model["a.gguf"].extra_args.as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(
            last.per_model["old.gguf"].extra_args.as_deref(),
            Some("-c 2"),
            "every per_model entry"
        );
        let file = fs::read_to_string(&path).unwrap();
        assert!(!file.contains("sk-"), "no key reaches the file: {file}");
        assert_eq!(
            started.extra_args.as_deref(),
            Some(format!("--alias x --api-key=sk-new {kept}").as_str()),
            "the started config is not changed"
        );
    }

    #[test]
    fn a_malformed_last_used_record_reads_as_none_and_the_store_still_loads() {
        let dir = TempDir::new("last-used-malformed");
        let path = dir.path().join("presets.json");
        let preset = r#"{"id":"a","name":"A","model_path":"/m/a.gguf","host":"127.0.0.1","port":8080,"created_at":1}"#;
        for bad in [
            r#""not a record""#,
            r#"{"preset_id":null,"per_model":{}}"#,
            r#"{"config":{"model_path":"/m/a.gguf","host":"127.0.0.1","port":8080},"preset_id":null,"per_model":{"/m/a.gguf":{"ctx_size":"big"}}}"#,
            r#"{"config":{"model_path":"/m/a.gguf","host":"127.0.0.1","port":"x"},"preset_id":null,"per_model":{}}"#,
            "null",
        ] {
            fs::write(
                &path,
                format!(r#"{{"presets":[{preset}],"default_id":"a","last_used":{bad}}}"#),
            )
            .unwrap();
            let store = load_store_at(&path, false).unwrap_or_else(|e| panic!("{bad}: {e}"));
            assert!(store.last_used.is_none(), "{bad}");
            assert_eq!(
                (store.presets.len(), store.default_id.as_deref()),
                (1, Some("a")),
                "{bad}"
            );
            assert!(
                !store.other.contains_key("last_used"),
                "{bad}: not kept as an unknown field"
            );
        }
        // The next write replaces the bad record.
        record_last_used_at(
            &crate::paths::root_tests::fixed(dir.path()),
            at(&path),
            &config_for("/m/a.gguf", serde_json::json!({})),
            None,
        )
        .unwrap();
        assert_eq!(
            load_store_at(&path, false)
                .unwrap()
                .last_used
                .unwrap()
                .config
                .model_path,
            "/m/a.gguf"
        );
    }

    #[test]
    fn a_store_without_last_used_serializes_as_before() {
        let store: PresetStore =
            serde_json::from_str(r#"{"presets":[],"default_id":null}"#).unwrap();
        assert_eq!(
            serde_json::to_value(&store).unwrap(),
            serde_json::json!({"presets":[],"default_id":null})
        );
    }

    #[test]
    fn configs_without_extension_values_serialize_as_before() {
        let config: crate::commands::server::ServerConfig = serde_json::from_value(
            serde_json::json!({"model_path":"m","host":"127.0.0.1","port":1}),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&config).unwrap(),
            serde_json::json!({"model_path":"m","host":"127.0.0.1","port":1,"ctx_size":null,"n_gpu_layers":null,"threads":null,"extra_args":null})
        );
    }

    #[test]
    fn persisted_host_changes_cannot_reuse_an_old_confirmation() {
        let mut preset = fixture("0.0.0.0");
        record_confirmation(&mut preset, true);
        assert!(crate::net::preset_confirmation_matches(&preset));
        assert!(chrono::DateTime::parse_from_rfc3339(
            preset.nonloopback_confirmed_at.as_deref().unwrap()
        )
        .is_ok());
        preset.host = "192.0.2.15".into();
        assert!(!crate::net::preset_confirmation_matches(&preset));
        record_confirmation(&mut preset, false);
        assert!(preset.nonloopback_confirmed_at.is_none());
        assert!(preset.nonloopback_confirmed_host.is_none());
        record_confirmation(&mut preset, true);
        preset.host = "127.0.0.1".into();
        record_confirmation(&mut preset, false);
        assert!(preset.nonloopback_confirmed_at.is_none());
        assert!(preset.nonloopback_confirmed_host.is_none());
    }

    #[test]
    fn fr11_configured_presets_readonly_rejects_missing_and_corrupt_stores() {
        let dir = TempDir::new("presets-errors");
        let path = dir.path().join("custom.json");
        assert!(load_store_at(&path, true).unwrap().presets.is_empty());
        assert!(load_store_at(&path, false).is_err());
        // The lock lives in another folder, so `dir` holds only the store.
        let (_locks, root) = crate::paths::root_tests::temp_root("presets-errors-locks");
        assert!(clear_store_at(&root, || Ok((path.clone(), false))).is_err());
        assert!(!path.exists());
        for corrupt in [&b" \t"[..], &b"broken json"[..], &b"\xff"[..]] {
            fs::write(&path, corrupt).unwrap();
            assert!(load_store_at(&path, false).is_err());
            assert_eq!(fs::read(&path).unwrap(), corrupt);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn fr11_preset_mutations_archive_corruption_and_keep_the_archive_on_later_writes() {
        for corrupt in [&b"{\"presets\": 1}"[..], &b" \t"[..], &b"\xff"[..]] {
            let dir = TempDir::new("presets-recover");
            let path = dir.path().join("presets.json");
            fs::write(&path, corrupt).unwrap();
            clear_store_at(&crate::paths::root_tests::fixed(dir.path()), || {
                Ok((path.clone(), false))
            })
            .unwrap();
            let reloaded = load_store_at(&path, false).unwrap();
            assert!(reloaded.presets.is_empty());
            assert!(reloaded.default_id.is_none());
            assert!(reloaded.last_used.is_none());
            let archives = crate::paths::recovery::archives_at(&path).unwrap();
            assert_eq!(archives.len(), 1);
            assert_eq!(fs::read(&archives[0]).unwrap(), corrupt);

            create_preset_at(
                &crate::paths::root_tests::fixed(dir.path()),
                at(&path),
                fixture("127.0.0.1"),
                false,
                &Asked::default(),
                |_| Ok(None),
            )
            .unwrap();
            assert_eq!(
                load_store_at(&path, false).unwrap().default_id.as_deref(),
                Some("fixture")
            );
            assert_eq!(
                crate::paths::recovery::archives_at(&path).unwrap(),
                archives
            );
            assert_eq!(fs::read(&archives[0]).unwrap(), corrupt);
        }
    }

    #[test]
    fn fr11_desktop_preset_list_preserves_default_whitespace_and_valid_unknown_fields() {
        let dir = TempDir::new("presets-list-recovery");
        let path = dir.path().join("presets.json");
        let list = |allow_missing| {
            let _storage = crate::paths::storage_mutex().lock().unwrap();
            load_store_recovering_at(&path, allow_missing, &mut false)
        };
        let blank = b" \t\n";
        fs::write(&path, blank).unwrap();
        assert!(list(true).unwrap().presets.is_empty());
        assert_eq!(fs::read(&path).unwrap(), blank);
        assert!(crate::paths::recovery::archives_at(&path)
            .unwrap()
            .is_empty());

        let valid =
            br#"{"presets":[],"default_id":null,"last_used":"unsupported","future":{"value":1}}"#;
        fs::write(&path, valid).unwrap();
        let store = list(false).unwrap();
        assert!(store.last_used.is_none());
        assert_eq!(store.other["future"], serde_json::json!({"value": 1}));
        assert_eq!(fs::read(&path).unwrap(), valid);
        assert!(crate::paths::recovery::archives_at(&path)
            .unwrap()
            .is_empty());

        let corrupt = b"{\"presets\":";
        fs::write(&path, corrupt).unwrap();
        assert!(list(false).unwrap().presets.is_empty());
        assert!(load_store_at(&path, false).unwrap().presets.is_empty());
        let archives = crate::paths::recovery::archives_at(&path).unwrap();
        assert_eq!(archives.len(), 1);
        fs::remove_file(&path).unwrap();
        assert!(list(false).is_err());
        assert!(!path.exists());
        fs::create_dir(&path).unwrap();
        assert!(list(false).is_err());
        assert!(path.is_dir());
        assert_eq!(
            crate::paths::recovery::archives_at(&path).unwrap(),
            archives
        );
        assert_eq!(fs::read(&archives[0]).unwrap(), corrupt);
    }

    #[test]
    fn fr11_preset_bind_confirmation_and_policy_refusal_leave_corrupt_bytes_intact() {
        let dir = TempDir::new("presets-recovery-gates");
        let path = dir.path().join("presets.json");
        let corrupt = b"broken";
        fs::write(&path, corrupt).unwrap();
        let bind = create_preset_at(
            &crate::paths::root_tests::fixed(dir.path()),
            at(&path),
            fixture("0.0.0.0"),
            false,
            &Asked::default(),
            |_| Ok(None),
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            serde_json::to_value(bind.unwrap()).unwrap()["status"],
            "confirm_nonloopback"
        );
        #[cfg(target_os = "macos")]
        assert!(bind.is_err());
        let blocked = create_preset_at(
            &crate::paths::root_tests::fixed(dir.path()),
            at(&path),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| {
                Ok(Some(
                    Decision::refuse("Refused by policy: example.").blocking_save(),
                ))
            },
        )
        .unwrap();
        assert!(matches!(blocked, PresetWriteResult::Refused(_)));
        assert_eq!(fs::read(&path).unwrap(), corrupt);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn fr11_preset_publication_failure_leaves_existing_valid_file() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let dir = TempDir::new("presets-publish-failure");
        let path = dir.path().join("presets.json");
        let before = br#"{"presets":[],"default_id":null,"future":true}"#;
        fs::write(&path, before).unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)
            .unwrap();
        // The lock lives in another folder, so `dir` holds only the store.
        let (_locks, root) = crate::paths::root_tests::temp_root("presets-publish-failure-locks");
        assert!(create_preset_at(
            &root,
            at(&path),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None)
        )
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        drop(held);
        // The failed publication released the lock.
        create_preset_at(
            &root,
            at(&path),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(
            load_store_at(&path, false).unwrap().default_id.as_deref(),
            Some("fixture")
        );
    }

    #[test]
    fn fr11_eight_concurrent_preset_edits_keep_every_change_and_absolute_model_path() {
        let dir = TempDir::new("presets-concurrent");
        let path = dir.path().join("presets.json");
        let corrupt = b"broken json";
        fs::write(&path, corrupt).unwrap();
        let root = crate::paths::root_tests::fixed(dir.path());
        std::thread::scope(|scope| {
            for index in 0..8 {
                let path = &path;
                let root = &root;
                scope.spawn(move || {
                    mutate_store(
                        root,
                        || Ok((path.clone(), false)),
                        |store| {
                            store.presets.push(Preset {
                                id: format!("p{index}"),
                                name: format!("preset {index}"),
                                model_path: r"\\server\models\model.gguf".into(),
                                host: "127.0.0.1".into(),
                                port: 8080,
                                created_at: 0,
                                ctx_size: None,
                                n_gpu_layers: None,
                                threads: None,
                                extra_args: None,
                                advanced: None,
                                nonloopback_confirmed_at: None,
                                nonloopback_confirmed_host: None,
                                options_confirmed: None,
                                extensions: ExtensionValues::new(),
                                other: Default::default(),
                            });
                            Ok(())
                        },
                    )
                    .unwrap();
                });
            }
        });
        let store = load_store_at(&path, false).unwrap();
        assert_eq!(store.presets.len(), 8);
        let archives = crate::paths::recovery::archives_at(&path).unwrap();
        assert_eq!(archives.len(), 1);
        assert_eq!(fs::read(&archives[0]).unwrap(), corrupt);
        assert!(store
            .presets
            .iter()
            .all(|preset| preset.model_path == r"\\server\models\model.gguf"));
    }

    const WRITER_DIR: &str = "ION_PRESET_WRITER_DIR";
    const WRITER_ID: &str = "ION_PRESET_WRITER_ID";
    const WRITES: usize = 50;
    /// Two-writer runs tried before the test gives up on seeing contention.
    const WRITER_RUNS: usize = 5;

    /// The child half of `fr1_two_processes_writing_50_presets_each_lose_none`:
    /// once the parent's `go` file appears, 50 preset creations through the
    /// data root, with ids `c<writer>-<n>`. Without the parent's variables it
    /// does nothing.
    #[test]
    fn fr1_preset_writer_child() {
        let Some(dir) = std::env::var_os(WRITER_DIR).map(PathBuf::from) else {
            return;
        };
        let writer = std::env::var(WRITER_ID).unwrap();
        let root = crate::paths::root_tests::fixed(&dir);
        fs::write(dir.join(format!("ready-{writer}")), b"").unwrap();
        // Both writers spin rather than sleep, so they leave the barrier
        // together: 50 uncontended writes can take under 10 ms, less than one
        // sleeping poll's wake-up delay on a loaded machine.
        let go = dir.join("go");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !go.exists() {
            assert!(std::time::Instant::now() < deadline, "go never appeared");
            std::hint::spin_loop();
        }
        for n in 0..WRITES {
            let mut preset = fixture("127.0.0.1");
            preset.id = format!("c{writer}-{n}");
            preset.name = preset.id.clone();
            create_preset_at(
                &root,
                || store_location(&root),
                preset,
                false,
                &Asked::default(),
                |_| Ok(None),
            )
            .unwrap();
        }
        let waits = crate::paths::store_lock::WAITS.load(std::sync::atomic::Ordering::Relaxed);
        fs::write(dir.join(format!("waits-{writer}")), waits.to_string()).unwrap();
        fs::write(dir.join(format!("done-{writer}")), b"").unwrap();
    }

    /// One run of two writer processes on a fresh data folder: every preset
    /// is kept and no temporary file is left. Returns each writer's lock
    /// waits.
    fn two_writers_lose_none() -> Vec<u64> {
        use crate::paths::store_lock::tests::{finish_child, spawn_child, wait_for};
        const CHILD: &str = "commands::presets::tests::fr1_preset_writer_child";
        let dir = TempDir::new("fr1-two-writers");
        let children: Vec<_> = ["0", "1"]
            .map(|writer| {
                spawn_child(
                    CHILD,
                    &[
                        (WRITER_DIR, dir.path().as_os_str()),
                        (WRITER_ID, writer.as_ref()),
                    ],
                )
            })
            .into_iter()
            .collect();
        for writer in ["0", "1"] {
            wait_for(&dir.path().join(format!("ready-{writer}")));
        }
        fs::write(dir.path().join("go"), b"").unwrap();
        for child in children {
            let (status, stderr) = finish_child(child, CHILD, std::time::Duration::from_secs(120));
            assert!(status.success(), "{stderr}");
        }
        let mut waits = Vec::new();
        for writer in ["0", "1"] {
            assert!(
                dir.path().join(format!("done-{writer}")).exists(),
                "writer {writer} ran its fixture"
            );
            let count = fs::read_to_string(dir.path().join(format!("waits-{writer}"))).unwrap();
            waits.push(count.trim().parse::<u64>().unwrap());
        }
        let store = list_presets_readonly(&crate::paths::root_tests::fixed(dir.path())).unwrap();
        let ids: std::collections::BTreeSet<_> = store
            .presets
            .iter()
            .map(|preset| preset.id.clone())
            .collect();
        let expected: std::collections::BTreeSet<_> = ["0", "1"]
            .iter()
            .flat_map(|writer| (0..WRITES).map(move |n| format!("c{writer}-{n}")))
            .collect();
        assert_eq!(store.presets.len(), 2 * WRITES);
        assert_eq!(ids, expected);
        assert!(store.default_id.is_some());
        let config: Vec<_> = crate::paths::root_tests::files(&dir.path().join("config"));
        assert_eq!(
            config,
            ["presets.json", "presets.lock"],
            "no temporary file is left"
        );
        waits
    }

    /// SDD-03 FR-1: two processes on one data folder each create 50 presets
    /// and the store keeps all 100.
    ///
    /// Every run must keep all 100. The writers must also have contended, so
    /// at least one waited for the other's lock. A loaded machine can still
    /// run them back to back, so the test tries at most `WRITER_RUNS` runs and
    /// fails only if none of them contended.
    #[test]
    fn fr1_two_processes_writing_50_presets_each_lose_none() {
        let mut runs = Vec::new();
        for run in 1..=WRITER_RUNS {
            let waits = two_writers_lose_none();
            eprintln!("run {run}: lock waits by writer: {waits:?}");
            let contended = waits.iter().sum::<u64>() > 0;
            runs.push(waits);
            if contended {
                return;
            }
        }
        panic!("the writers never contended in {WRITER_RUNS} runs: {runs:?}");
    }

    #[test]
    fn a_preset_write_waits_for_another_writer_of_the_same_root() {
        use crate::paths::store_lock::{lock_store, Store};
        let (dir, root) = crate::paths::root_tests::temp_root("presets-wait");
        let held = lock_store(&root, Store::Presets).unwrap();
        let writer = std::thread::spawn({
            let root = root.clone();
            move || {
                create_preset_at(
                    &root,
                    || store_location(&root),
                    fixture("127.0.0.1"),
                    false,
                    &Asked::default(),
                    |_| Ok(None),
                )
                .map(|_| ())
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !dir.path().join("config").join("presets.json").exists(),
            "the writer waits"
        );
        drop(held);
        writer.join().unwrap().unwrap();
        assert_eq!(list_presets_readonly(&root).unwrap().presets.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn fr11_preset_writes_keep_private_modes_under_permissive_umask() {
        use std::os::unix::fs::PermissionsExt;

        const MARKER: &str = "ION_TEST_PRESETS_MODE_MARKER";
        let Some(marker) = std::env::var_os(MARKER) else {
            let dir = TempDir::new("presets-mode-parent");
            let marker = dir.path().join("child-done");
            crate::paths::bounded_child(
                "commands::presets::tests::fr11_preset_writes_keep_private_modes_under_permissive_umask",
                &[(MARKER, marker.as_os_str())],
                &marker,
            )
            .unwrap();
            return;
        };
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        let set = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap()
        };
        // The test child runs only this fixture. Keep the parent's umask untouched.
        let previous_umask = unsafe { libc::umask(0) };

        // A create immediately after recovering a corrupt private store.
        let dir = TempDir::new("presets-mode-recover");
        let path = dir.path().join("presets.json");
        let corrupt = b"{\"presets\":";
        fs::write(&path, corrupt).unwrap();
        set(&path, 0o600);
        create_preset_at(
            &crate::paths::root_tests::fixed(dir.path()),
            at(&path),
            fixture("127.0.0.1"),
            false,
            &Asked::default(),
            |_| Ok(None),
        )
        .unwrap();
        let archive = crate::paths::recovery::archives_at(&path)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            (mode(&path), mode(&archive)),
            (0o600, 0o600),
            "create after recovery"
        );
        assert_eq!(fs::read(&archive).unwrap(), corrupt);
        assert_eq!(
            load_store_at(&path, false).unwrap().default_id.as_deref(),
            Some("fixture")
        );

        // An ordinary write tightens a group-readable store to owner-only.
        let dir = TempDir::new("presets-mode-write");
        let path = dir.path().join("presets.json");
        fs::write(&path, br#"{"presets":[],"default_id":null}"#).unwrap();
        set(&path, 0o640);
        // The lock lives in another folder, so `dir` holds only the store.
        let (_locks, root) = crate::paths::root_tests::temp_root("presets-mode-write-locks");
        record_last_used_at(
            &root,
            at(&path),
            &config_for("a.gguf", serde_json::json!({})),
            None,
        )
        .unwrap();
        assert_eq!(mode(&path), 0o600, "last-used record");
        assert!(load_store_at(&path, false).unwrap().last_used.is_some());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        unsafe { libc::umask(previous_umask) };
        fs::write(marker, b"").unwrap();
    }
}

/// Verify preset membership from the store on every independent resolution.
pub(crate) fn recorded_preset(
    root: &DataRoot,
    config: &ServerConfig,
) -> Option<crate::launch_policy::RecordedPreset> {
    recorded_preset_from(config, || list_presets_readonly(root))
}

fn recorded_preset_from(
    config: &ServerConfig,
    read: impl FnOnce() -> IonResult<PresetStore>,
) -> Option<crate::launch_policy::RecordedPreset> {
    let id = config.preset_id.as_deref()?;
    let store = read().ok()?;
    let preset = store.presets.iter().find(|preset| preset.id == id)?;
    matching_preset(config, preset)
}

fn matching_preset(
    config: &ServerConfig,
    preset: &Preset,
) -> Option<crate::launch_policy::RecordedPreset> {
    if config.preset_id.as_deref() != Some(&preset.id) || config.model_path != preset.model_path {
        return None;
    }
    let supplied = serde_json::to_value(config).ok()?;
    let saved = serde_json::to_value(preset).ok()?;
    let mut fields = Vec::new();
    for key in [
        "model_path",
        "host",
        "port",
        "ctx_size",
        "n_gpu_layers",
        "threads",
        "extra_args",
    ] {
        if let Some(value) = supplied.get(key).filter(|value| !value.is_null()) {
            if saved.get(key) == Some(value) {
                fields.push(key.to_string());
            }
        }
    }
    if let Some(advanced) = supplied.get("advanced").and_then(|v| v.as_object()) {
        for (key, value) in advanced {
            if !value.is_null() && saved.get("advanced").and_then(|v| v.get(key)) == Some(value) {
                fields.push(format!("advanced/{key}"));
            }
        }
    }
    Some(crate::launch_policy::RecordedPreset {
        id: preset.id.clone(),
        name: preset.name.clone(),
        fields,
    })
}

#[cfg(test)]
mod preset_membership_tests {
    use super::*;
    #[test]
    fn missing_deleted_and_changed_stores_are_rechecked() {
        let temp = crate::commands::models::test_dirs::TempDir::new("preset-provenance");
        let path = temp.path().join("presets.json");
        let preset: Preset = serde_json::from_value(serde_json::json!({
            "id":"one","name":"Before","model_path":"model.gguf","host":"127.0.0.1","port":8080,"created_at":0
        })).unwrap();
        let config = preset.server_config();
        assert!(recorded_preset_from(&config, || load_store_at(&path, true)).is_none());
        let write = |name: &str| {
            let mut value = serde_json::to_value(&preset).unwrap();
            value["name"] = name.into();
            fs::write(
                &path,
                serde_json::to_vec(&serde_json::json!({"presets":[value],"default_id":null}))
                    .unwrap(),
            )
            .unwrap();
        };
        write("Before");
        assert_eq!(
            recorded_preset_from(&config, || load_store_at(&path, true))
                .unwrap()
                .name,
            "Before"
        );
        write("After");
        assert_eq!(
            recorded_preset_from(&config, || load_store_at(&path, true))
                .unwrap()
                .name,
            "After"
        );
        fs::write(&path, r#"{"presets":[],"default_id":null}"#).unwrap();
        assert!(recorded_preset_from(&config, || load_store_at(&path, true)).is_none());
        fs::write(&path, "invalid").unwrap();
        assert!(recorded_preset_from(&config, || load_store_at(&path, true)).is_none());
    }

    #[test]
    fn matching_explicit_fields_follow_fresh_preset_contents() {
        let mut preset: Preset = serde_json::from_value(serde_json::json!({
            "id":"one","name":"Fixture","model_path":"model.gguf","host":"127.0.0.1","port":8080,"created_at":0,
            "advanced":{"kv_unified":false,"temperature":0.7,"cpu_moe":true,"split_mode":"layer","n_cpu_moe":0,"model_alias":"short","reasoning":"on","reasoning_budget":20,"spec_type":"ngram-mod","mmproj":"/m/mmproj.gguf"}, "extensions":{"unknown":{"future":true}},
            "future_preset_field":17
        })).unwrap();
        let mut config = preset.server_config();
        let found = matching_preset(&config, &preset).unwrap();
        assert!(found.fields.contains(&"advanced/kv_unified".into()));
        assert!(found.fields.contains(&"advanced/cpu_moe".into()));
        assert!(found.fields.contains(&"advanced/n_cpu_moe".into()));
        assert!(found.fields.contains(&"advanced/split_mode".into()));
        assert!(found.fields.contains(&"advanced/model_alias".into()));
        assert!(found.fields.contains(&"advanced/reasoning".into()));
        assert!(found.fields.contains(&"advanced/reasoning_budget".into()));
        assert!(found.fields.contains(&"advanced/spec_type".into()));
        assert!(found.fields.contains(&"advanced/mmproj".into()));
        config.advanced.as_mut().unwrap().split_mode = Some("row".into());
        assert!(!matching_preset(&config, &preset)
            .unwrap()
            .fields
            .contains(&"advanced/split_mode".into()));

        assert!(!found.fields.contains(&"ctx_size".into()));
        config.advanced.as_mut().unwrap().temperature = Some(0.8);
        assert!(!matching_preset(&config, &preset)
            .unwrap()
            .fields
            .contains(&"advanced/temperature".into()));
        preset.advanced.as_mut().unwrap().temperature = Some(0.8);
        assert!(matching_preset(&config, &preset)
            .unwrap()
            .fields
            .contains(&"advanced/temperature".into()));
        config.model_path = "other.gguf".into();
        assert!(matching_preset(&config, &preset).is_none());
        config.model_path = preset.model_path.clone();
        config.preset_id = Some("deleted".into());
        assert!(matching_preset(&config, &preset).is_none());
        let saved = serde_json::to_value(preset).unwrap();
        assert_eq!(saved["future_preset_field"], 17);
        assert_eq!(saved["extensions"]["unknown"]["future"], true);
    }
}
