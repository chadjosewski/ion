//! Herd's own checks that concern this computer's setup or the launch's own
//! address, port and key option, made by a launch check before any launch
//! policy provider, in the order a start meets them; the first failure is a
//! `setup` refusal. A start keeps its own errors for each of them, and a port
//! taken after the check is still a start error.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use super::{
    bind_probe, host_port, port_in_use_message, probe_host, BindProbe, ServerConfig,
    BIND_GUARD_TIMEOUT, PORT_PROBE_TIMEOUT,
};
use crate::launch_policy::decision::{
    setup_bind_unavailable, setup_engine_unavailable, setup_key_unverified, setup_port_taken,
};
use crate::launch_policy::Decision;
use crate::state::ServerSlot;
use crate::{HerdError, HerdResult};

/// How long a port that accepted no connection counts as free without
/// connecting to it again. The bind probe still runs on every check.
pub(crate) const FREE_PORT_REUSE: Duration = Duration::from_secs(5);

const SETUP_TIMED_OUT: &str =
    "Herd could not finish checking the engine, the key and the address in time. Check their paths and try again.";

/// What a setup read found wrong: `field` names what the finding marks.
pub(crate) enum Problem {
    /// Herd cannot verify the engine API key.
    Key { field: &'static str, text: String },
    /// Herd cannot find an engine program it can run.
    Engine { field: &'static str, text: String },
}

impl Problem {
    fn refusal(self) -> Decision {
        match self {
            Problem::Key { field, text } => setup_key_unverified(field, &text),
            Problem::Engine { field, text } => setup_engine_unavailable(field, &text),
        }
    }
}

/// The setup reads that look at files and Settings. Each runs on a blocking
/// thread; an error stays an error of the check.
#[derive(Clone, Copy)]
pub(crate) struct SetupReads {
    /// The launch's own API key option, for a launch beyond loopback.
    pub(crate) remote_key: fn(&ServerConfig) -> HerdResult<Option<Problem>>,
    /// The engine program, then Herd's own key file when the launch has no
    /// key option of its own.
    pub(crate) engine: fn(&ServerConfig) -> HerdResult<Option<Problem>>,
}

impl SetupReads {
    /// The reads a start makes on this computer.
    pub(crate) fn system() -> Self {
        SetupReads { remote_key: system_remote_key, engine: system_engine }
    }

    /// Reads that find nothing wrong.
    #[cfg(test)]
    pub(crate) fn fine() -> Self {
        SetupReads { remote_key: |_| Ok(None), engine: |_| Ok(None) }
    }
}

/// Herd's setup checks, with the ports recently found free.
pub(crate) struct Setup {
    reads: SetupReads,
    /// When each (host, port) last accepted no connection.
    free_ports: std::sync::Mutex<HashMap<(String, u16), Instant>>,
}

impl Setup {
    pub(crate) fn new(reads: SetupReads) -> Self {
        Setup { reads, free_ports: std::sync::Mutex::default() }
    }

    /// The first setup problem a start of `config` would meet, as a refusal:
    /// the bind address, the launch's own key option, the port (unless the
    /// server in `slot` holds that port number), then the engine program and
    /// Herd's own key file. `None` when there is none.
    pub(crate) async fn refusal(
        &self,
        config: &ServerConfig,
        slot: &Mutex<ServerSlot>,
    ) -> HerdResult<Option<Decision>> {
        if let Some(text) = crate::net::bind_problem(&config.host) {
            return Ok(Some(setup_bind_unavailable(&config.host, &text)));
        }
        if let Some(problem) = blocking_read(self.reads.remote_key, config).await? {
            return Ok(Some(problem.refusal()));
        }
        if let Some(refusal) = self.port_refusal(config, slot).await {
            return Ok(Some(refusal));
        }
        Ok(blocking_read(self.reads.engine, config).await?.map(Problem::refusal))
    }

    /// The port step. Herd's own server, in any phase, holds its port: a
    /// switch stops it first, and a plain Start is refused while it runs. A
    /// server Herd's app did not start is not in the slot, so its port is a
    /// setup problem.
    async fn port_refusal(&self, config: &ServerConfig, slot: &Mutex<ServerSlot>) -> Option<Decision> {
        let (host, port) = (config.host.as_str(), config.port);
        let held = slot.lock().await.current.as_ref().is_some_and(|h| h.config.port == port);
        if held {
            return None;
        }
        let endpoint = host_port(host, port);
        match bind_probe(host, port).await {
            BindProbe::NotHere => {
                let text = format!(
                    "{endpoint} is not an address of this computer, or Herd cannot look it up. \
                     Use 127.0.0.1, 0.0.0.0 or an address this computer has."
                );
                return Some(setup_bind_unavailable(host, &text));
            }
            BindProbe::InUse => return Some(setup_port_taken(&endpoint, &port_in_use_message(host, port))),
            // A bind that fails otherwise is left to the connect, as a start does.
            BindProbe::Free | BindProbe::Unknown => {}
        }
        if self.free(host, port) {
            return None;
        }
        let connect = tokio::net::TcpStream::connect((probe_host(host), port));
        if matches!(tokio::time::timeout(PORT_PROBE_TIMEOUT, connect).await, Ok(Ok(_))) {
            return Some(setup_port_taken(&endpoint, &port_in_use_message(host, port)));
        }
        self.remember_free(host, port);
        None
    }

    fn remember_free(&self, host: &str, port: u16) {
        self.note_free(host, port, Instant::now());
    }

    fn free(&self, host: &str, port: u16) -> bool {
        self.was_free(host, port, Instant::now())
    }

    #[cfg(test)]
    fn remember_free_at(&self, host: &str, port: u16, at: Instant) {
        self.note_free(host, port, at);
    }

    #[cfg(test)]
    fn free_at(&self, host: &str, port: u16, now: Instant) -> bool {
        self.was_free(host, port, now)
    }

    #[cfg(test)]
    fn forget_free(&self) {
        self.ports().clear();
    }

    /// Records (host, port) as free at `at`, dropping answers older than
    /// `FREE_PORT_REUSE`.
    fn note_free(&self, host: &str, port: u16, at: Instant) {
        let mut ports = self.ports();
        ports.retain(|_, seen| at.saturating_duration_since(*seen) < FREE_PORT_REUSE);
        ports.insert((host.to_owned(), port), at);
    }

    /// Whether (host, port) was found free less than `FREE_PORT_REUSE` before `now`.
    fn was_free(&self, host: &str, port: u16, now: Instant) -> bool {
        self.ports()
            .get(&(host.to_owned(), port))
            .is_some_and(|seen| now.saturating_duration_since(*seen) < FREE_PORT_REUSE)
    }

    fn ports(&self) -> std::sync::MutexGuard<'_, HashMap<(String, u16), Instant>> {
        // The map holds only timestamps, so a panic elsewhere leaves it usable.
        self.free_ports.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Runs `read` on a blocking thread, bounded by `BIND_GUARD_TIMEOUT`.
async fn blocking_read(
    read: fn(&ServerConfig) -> HerdResult<Option<Problem>>,
    config: &ServerConfig,
) -> HerdResult<Option<Problem>> {
    let config = config.clone();
    tokio::time::timeout(BIND_GUARD_TIMEOUT, tokio::task::spawn_blocking(move || read(&config)))
        .await
        .map_err(|_| HerdError::Server(SETUP_TIMED_OUT.into()))?
        .map_err(|e| HerdError::Server(format!("setup check stopped: {e}")))?
}

/// The launch's own key option, as a remote start checks it. Loopback reads
/// no Settings, as a start does.
fn system_remote_key(config: &ServerConfig) -> HerdResult<Option<Problem>> {
    if crate::net::is_loopback(&config.host) {
        return Ok(None);
    }
    let settings = crate::commands::settings::get_settings_sync()?;
    Ok(crate::net::remote_key_problem(config, settings.extra_args.as_deref())?
        .map(|text| Problem::Key { field: "extra_args", text }))
}

/// llama-server as a start resolves it, then Herd's own key file when the
/// Extra arguments carry no key option, read without creating it.
#[cfg(not(target_os = "macos"))]
fn system_engine(config: &ServerConfig) -> HerdResult<Option<Problem>> {
    let settings = crate::commands::settings::get_settings_sync()?;
    let configured = settings.llama_server_path.as_deref();
    if let Err(e) = crate::engine::llamacpp::resolve_llama_server(configured) {
        // A blank Settings path is not set: the search found nothing.
        let field = if configured.is_some_and(|p| !p.trim().is_empty()) {
            "settings/llama_server_path"
        } else {
            "engine"
        };
        return Ok(Some(Problem::Engine { field, text: e.detail() }));
    }
    #[cfg(any(windows, target_os = "linux"))]
    if crate::net::explicit_key_args(config, settings.extra_args.as_deref())?.is_none() {
        if let Err(e) = crate::engine_key::inspect_key() {
            return Ok(Some(Problem::Key { field: "engine", text: e.detail() }));
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = config;
    Ok(None)
}

/// MLX's Python environment.
#[cfg(target_os = "macos")]
fn system_engine(_config: &ServerConfig) -> HerdResult<Option<Problem>> {
    Ok(crate::engine::mlx::venv_python()
        .err()
        .map(|e| Problem::Engine { field: "engine", text: e.detail() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_port_that_accepted_nothing_is_reused_and_only_briefly() {
        let setup = Setup::new(SetupReads::fine());
        let now = Instant::now();
        setup.remember_free_at("127.0.0.1", 8080, now);
        assert!(setup.free_at("127.0.0.1", 8080, now + Duration::from_secs(4)));
        assert!(!setup.free_at("127.0.0.1", 8081, now));
        assert!(!setup.free_at("127.0.0.1", 8080, now + FREE_PORT_REUSE));
        setup.forget_free();
        assert!(!setup.free_at("127.0.0.1", 8080, now));
    }
}
