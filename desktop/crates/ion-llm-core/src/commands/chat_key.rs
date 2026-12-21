//! **Copy API key** on Home's running card: the backend puts ion's own engine
//! key on the system clipboard, for the chat page's key prompt. The key never
//! crosses IPC: the webview gets only a status, and has no clipboard
//! permission of its own.
use serde::Serialize;

use crate::commands::server::ServerConfig;
use crate::paths::DataRoot;
use crate::{AppState, IonError, IonResult};

/// What Copy API key did. It carries no key bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CopyKeyStatus {
    /// ion's own engine key is on the clipboard.
    Copied,
    /// The launch passes its own API key option, so ion's key is not the
    /// one the engine checks; nothing was copied.
    OwnKey,
    /// ion has no engine key file yet; nothing was copied.
    NoKey,
    /// ion handed the key to the clipboard, which did not confirm in time
    /// that it took it: pasting shows whether it did.
    Unconfirmed,
}

/// What a clipboard writer could tell about its write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// The key is on the clipboard.
    Confirmed,
    /// The write started but did not report its end in time.
    Unconfirmed,
}

/// Copies the key `read` gives with `write`, unless the launch passes its own
/// key option (`own_key`), in which case nothing is read.
pub(crate) fn copy_key_with(
    read: impl FnOnce() -> IonResult<Option<String>>,
    own_key: bool,
    write: impl FnOnce(String) -> IonResult<Written>,
) -> IonResult<CopyKeyStatus> {
    if own_key {
        return Ok(CopyKeyStatus::OwnKey);
    }
    match read()? {
        Some(key) => Ok(match write(key)? {
            Written::Confirmed => CopyKeyStatus::Copied,
            Written::Unconfirmed => CopyKeyStatus::Unconfirmed,
        }),
        None => Ok(CopyKeyStatus::NoKey),
    }
}

/// Whether Settings' extra arguments (`settings_extra`), then the running
/// launch's own, pass a key option: the check a remote start makes
/// (`net::explicit_key_args`). Without a launch, Settings' alone.
#[cfg(any(windows, target_os = "linux"))]
fn passes_own_key(settings_extra: Option<&str>, launch: Option<&ServerConfig>) -> IonResult<bool> {
    match launch {
        Some(config) => Ok(crate::net::explicit_key_args(config, settings_extra)?.is_some()),
        None => Ok(crate::net::has_key_argument(
            &crate::engine::llamacpp::parse_extra_args(settings_extra.unwrap_or(""), "Settings")?,
        )),
    }
}

/// The configuration of the server Home shows as running: ion's own
/// (`managed`), or else the preset ion's sign-in task is bound to, which is
/// the preset that task launches.
#[cfg(any(windows, target_os = "linux"))]
fn running_launch(
    root: &DataRoot,
    managed: Option<ServerConfig>,
) -> IonResult<Option<ServerConfig>> {
    if managed.is_some() {
        return Ok(managed);
    }
    let Some(id) = crate::commands::settings::autostart_bound_preset_id(root)? else {
        return Ok(None);
    };
    let store = crate::commands::presets::list_presets_readonly(root)?;
    Ok(store
        .presets
        .into_iter()
        .find(|preset| preset.id == id)
        .map(|preset| preset.server_config()))
}

/// How the running server's key is read.
type ReadKey = fn(&DataRoot) -> IonResult<Option<String>>;

/// `(own_key, read)` for the running server: whether its launch passes its own
/// key option, and how ion's key file is read.
#[cfg(any(windows, target_os = "linux"))]
fn key_source(root: &DataRoot, managed: Option<ServerConfig>) -> IonResult<(bool, ReadKey)> {
    let settings = crate::commands::settings::get_settings_sync(root)?;
    let launch = running_launch(root, managed)?;
    let own_key = passes_own_key(settings.extra_args.as_deref(), launch.as_ref())?;
    Ok((own_key, crate::engine_key::read_existing_key))
}

/// MLX serves without an engine key, so there is none to copy.
#[cfg(not(any(windows, target_os = "linux")))]
fn key_source(_root: &DataRoot, _managed: Option<ServerConfig>) -> IonResult<(bool, ReadKey)> {
    fn no_key(_root: &DataRoot) -> IonResult<Option<String>> {
        Ok(None)
    }
    Ok((false, no_key))
}

/// Hands ion's own engine key to `write` (the desktop's clipboard writer),
/// unless the running launch passes its own key option or ion has no key
/// file yet, and returns only what it did, never the key.
pub async fn copy_engine_key(
    state: AppState,
    write: impl FnOnce(&str) -> IonResult<Written> + Send + 'static,
) -> IonResult<CopyKeyStatus> {
    // The slot lock is released before any file is read.
    let managed = state
        .server
        .lock()
        .await
        .current
        .as_ref()
        .map(|server| server.config.clone());
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || {
        let (own_key, read) = key_source(&root, managed)?;
        copy_key_with(|| read(&root), own_key, move |key| write(&key))
    })
    .await
    .map_err(|e| IonError::internal(format!("Key copy stopped: {e}. Try Copy API key again.")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_the_key_returns_no_key_bytes() {
        let mut written = None;
        let status = copy_key_with(
            || Ok(Some("synthetic-key-0123".into())),
            false,
            |key| {
                written = Some(key);
                Ok(Written::Confirmed)
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::to_string(&status).unwrap(),
            r#"{"status":"copied"}"#
        );
        assert_eq!(written.as_deref(), Some("synthetic-key-0123"));
        let mut called = false;
        let own = copy_key_with(
            || Ok(Some("synthetic-key-0123".into())),
            true,
            |_| {
                called = true;
                Ok(Written::Confirmed)
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::to_string(&own).unwrap(),
            r#"{"status":"own_key"}"#
        );
        assert!(!called, "a launch with its own key option copies nothing");
        let none = copy_key_with(|| Ok(None), false, |_| Ok(Written::Confirmed)).unwrap();
        assert_eq!(
            serde_json::to_string(&none).unwrap(),
            r#"{"status":"no_key"}"#
        );
        let unconfirmed = copy_key_with(
            || Ok(Some("synthetic-key-0123".into())),
            false,
            |_| Ok(Written::Unconfirmed),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_string(&unconfirmed).unwrap(),
            r#"{"status":"unconfirmed"}"#
        );
    }

    #[test]
    fn a_launch_with_its_own_key_option_reads_no_key_and_a_failed_write_is_an_error() {
        let own = copy_key_with(
            || panic!("the key file is not read"),
            true,
            |_| panic!("nothing is written"),
        );
        assert_eq!(own.unwrap(), CopyKeyStatus::OwnKey);
        let failed = copy_key_with(
            || Ok(Some("synthetic-key-0123".into())),
            false,
            |_| {
                Err(IonError::internal("ion could not use the clipboard. Check clipboard access and try Copy API key again.".into()))
            },
        );
        assert_eq!(
            failed.unwrap_err().detail(),
            "ion could not use the clipboard. Check clipboard access and try Copy API key again."
        );
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn the_own_key_option_is_read_from_settings_then_the_launch() {
        let launch = |extra: Option<&str>| ServerConfig {
            preset_id: None,
            model_path: "/m/a.gguf".into(),
            host: "127.0.0.1".into(),
            port: 8080,
            ctx_size: None,
            n_gpu_layers: None,
            threads: None,
            extra_args: extra.map(str::to_owned),
            advanced: None,
            extensions: Default::default(),
        };
        assert!(!passes_own_key(None, Some(&launch(None))).unwrap());
        assert!(
            !passes_own_key(Some("--threads 4"), Some(&launch(Some("--alias example")))).unwrap()
        );
        assert!(
            passes_own_key(Some("--api-key synthetic"), Some(&launch(None))).unwrap(),
            "Settings' option counts"
        );
        assert!(
            passes_own_key(None, Some(&launch(Some("--api-key-file /k")))).unwrap(),
            "the launch's option counts"
        );
        assert!(
            passes_own_key(Some("--api-key=synthetic"), None).unwrap(),
            "without a launch, Settings' alone"
        );
        assert!(!passes_own_key(Some("--alias example"), None).unwrap());
        assert!(
            passes_own_key(Some("'unclosed"), None).is_err(),
            "arguments Start would refuse stay an error"
        );
    }
}
