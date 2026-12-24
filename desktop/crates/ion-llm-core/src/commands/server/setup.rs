//! ion's own checks that concern this computer's setup or the launch's own
//! address, port and key option, made by a launch check before any launch
//! policy provider, in the order a start meets them; the first failure is a
//! `setup` refusal. A start keeps its own errors for each of them, and a port
//! taken after the check is still a start error.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use super::sign_in::SignInEngine;
use super::{
    accepts_connection, bare_host, bind_probe, host_port, port_in_use_message,
    port_reserved_message, probe_host, BindProbe, ServerConfig, BIND_GUARD_TIMEOUT,
    PORT_PROBE_TIMEOUT,
};
use crate::launch_policy::decision::{
    setup_bind_unavailable, setup_engine_unavailable, setup_key_unverified, setup_port_reserved,
    setup_port_taken,
};
use crate::launch_policy::Decision;
use crate::paths::DataRoot;
use crate::state::ServerSlot;
use crate::{IonError, IonResult};

/// How long a port that accepted no connection counts as free without
/// connecting to it again. The bind probe still runs on every check.
pub(crate) const FREE_PORT_REUSE: Duration = Duration::from_secs(5);

const SETUP_TIMED_OUT: &str =
    "ion could not finish checking the engine, the key and the address in time. Check their paths and try again.";

/// What a setup read found wrong: `field` names what the finding marks.
pub(crate) enum Problem {
    /// ion cannot verify the engine API key.
    Key { field: &'static str, text: String },
    /// ion cannot find an engine program it can run.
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
    pub(crate) remote_key: fn(&DataRoot, &ServerConfig) -> IonResult<Option<Problem>>,
    /// The engine program, then ion's own key file when the launch has no
    /// key option of its own.
    pub(crate) engine: fn(&DataRoot, &ServerConfig) -> IonResult<Option<Problem>>,
}

impl SetupReads {
    /// The reads a start makes on this computer.
    pub(crate) fn system() -> Self {
        SetupReads {
            remote_key: system_remote_key,
            engine: system_engine,
        }
    }

    /// Reads that find nothing wrong.
    #[cfg(test)]
    pub(crate) fn fine() -> Self {
        SetupReads {
            remote_key: |_, _| Ok(None),
            engine: |_, _| Ok(None),
        }
    }
}

/// ion's setup checks, with the ports recently found free.
pub(crate) struct Setup {
    reads: SetupReads,
    /// When each (host, port) last accepted no connection.
    free_ports: std::sync::Mutex<HashMap<(String, u16), Instant>>,
}

impl Setup {
    pub(crate) fn new(reads: SetupReads) -> Self {
        Setup {
            reads,
            free_ports: std::sync::Mutex::default(),
        }
    }

    /// The first setup problem a start of `config` would meet, as a refusal:
    /// the bind address, the launch's own key option, the port (unless the
    /// server in `slot` holds that port number, or `sign_in`, the sign-in
    /// engine a switch replaces, holds `config`'s own address), then the
    /// engine program and ion's own key file. `None` when there is none.
    pub(crate) async fn refusal(
        &self,
        root: &DataRoot,
        config: &ServerConfig,
        slot: &Mutex<ServerSlot>,
        sign_in: Option<&SignInEngine>,
    ) -> IonResult<Option<Decision>> {
        if let Some(text) = crate::net::bind_problem(&config.host) {
            return Ok(Some(setup_bind_unavailable(&config.host, &text)));
        }
        if let Some(problem) = blocking_read(self.reads.remote_key, root, config).await? {
            return Ok(Some(problem.refusal()));
        }
        if let Some(refusal) = self.port_refusal(config, slot, sign_in).await {
            return Ok(Some(refusal));
        }
        Ok(blocking_read(self.reads.engine, root, config)
            .await?
            .map(Problem::refusal))
    }

    /// The port step. ion's own server, in any phase, holds its port: a
    /// switch stops it first, and a plain Start is refused while it runs. A
    /// server ion's app did not start is not in the slot, so its port is a
    /// setup problem, unless it is the sign-in engine a switch replaces and
    /// it holds this address.
    async fn port_refusal(
        &self,
        config: &ServerConfig,
        slot: &Mutex<ServerSlot>,
        sign_in: Option<&SignInEngine>,
    ) -> Option<Decision> {
        let (host, port) = (config.host.as_str(), config.port);
        let held = slot
            .lock()
            .await
            .current
            .as_ref()
            .is_some_and(|h| h.config.port == port);
        if held || sign_in.is_some_and(|engine| holds_address(engine, host, port)) {
            return None;
        }
        let endpoint = host_port(host, port);
        match bind_probe(host, port).await {
            BindProbe::NotHere => {
                let text = format!(
                    "{endpoint} is not an address of this computer, or ion cannot look it up. \
                     Use 127.0.0.1, 0.0.0.0 or an address this computer has."
                );
                return Some(setup_bind_unavailable(host, &text));
            }
            BindProbe::InUse => {
                return Some(setup_port_taken(
                    &endpoint,
                    &port_in_use_message(host, port),
                ))
            }
            // A port another account listens on can also fail the bind with
            // PermissionDenied: one that answers is in use, not reserved.
            BindProbe::Reserved => {
                return Some(if accepts_connection(host, port).await {
                    setup_port_taken(&endpoint, &port_in_use_message(host, port))
                } else {
                    setup_port_reserved(&endpoint, &port_reserved_message(host, port))
                })
            }
            // A bind that fails otherwise is left to the connect, as a start does.
            BindProbe::Free | BindProbe::Unknown => {}
        }
        if self.free(host, port) {
            return None;
        }
        let connect = tokio::net::TcpStream::connect((probe_host(host), port));
        if matches!(
            tokio::time::timeout(PORT_PROBE_TIMEOUT, connect).await,
            Ok(Ok(_))
        ) {
            return Some(setup_port_taken(
                &endpoint,
                &port_in_use_message(host, port),
            ));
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
        self.free_ports
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Whether `engine` holds `host:port`: the same port, and the same host or
/// one of the two serving on every address.
fn holds_address(engine: &SignInEngine, host: &str, port: u16) -> bool {
    let every = |host: &str| matches!(host, "0.0.0.0" | "::");
    let (theirs, ours) = (bare_host(&engine.host), bare_host(host));
    engine.port == port && (theirs.eq_ignore_ascii_case(ours) || every(theirs) || every(ours))
}

/// Runs `read` on a blocking thread, bounded by `BIND_GUARD_TIMEOUT`.
async fn blocking_read(
    read: fn(&DataRoot, &ServerConfig) -> IonResult<Option<Problem>>,
    root: &DataRoot,
    config: &ServerConfig,
) -> IonResult<Option<Problem>> {
    let (root, config) = (root.clone(), config.clone());
    tokio::time::timeout(
        BIND_GUARD_TIMEOUT,
        tokio::task::spawn_blocking(move || read(&root, &config)),
    )
    .await
    .map_err(|_| IonError::upstream(SETUP_TIMED_OUT.into(), true))?
    .map_err(|e| {
        IonError::internal(format!(
            "Setup check stopped: {e}. Restart ion and try again."
        ))
    })?
}

/// The launch's own key option, as a remote start checks it. Loopback reads
/// no Settings, as a start does.
fn system_remote_key(root: &DataRoot, config: &ServerConfig) -> IonResult<Option<Problem>> {
    if crate::net::is_loopback(&config.host) {
        return Ok(None);
    }
    let settings = crate::commands::settings::get_settings_sync(root)?;
    Ok(
        crate::net::remote_key_problem(config, settings.extra_args.as_deref())?.map(|text| {
            Problem::Key {
                field: "extra_args",
                text,
            }
        }),
    )
}

/// llama-server as a start resolves it, then ion's own key file when the
/// Extra arguments carry no key option, read without creating it.
#[cfg(not(target_os = "macos"))]
fn system_engine(root: &DataRoot, config: &ServerConfig) -> IonResult<Option<Problem>> {
    let settings = crate::commands::settings::get_settings_sync(root)?;
    let configured = settings.llama_server_path.as_deref();
    if let Err(e) = crate::engine::llamacpp::resolve_llama_server(root, configured) {
        return Ok(Some(Problem::Engine {
            field: engine_field(configured),
            text: e.detail(),
        }));
    }
    #[cfg(any(windows, target_os = "linux"))]
    if crate::net::explicit_key_args(config, settings.extra_args.as_deref())?.is_none() {
        if let Err(e) = crate::engine_key::inspect_key(root) {
            return Ok(Some(Problem::Key {
                field: "engine",
                text: e.detail(),
            }));
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = config;
    Ok(None)
}

/// The field an engine problem marks: the Settings path when one is set,
/// else `engine`. A blank Settings path is not set: the search found nothing.
#[cfg(not(target_os = "macos"))]
fn engine_field(configured: Option<&str>) -> &'static str {
    if configured.is_some_and(|p| !p.trim().is_empty()) {
        "settings/llama_server_path"
    } else {
        "engine"
    }
}

/// MLX's Python environment.
#[cfg(target_os = "macos")]
fn system_engine(root: &DataRoot, _config: &ServerConfig) -> IonResult<Option<Problem>> {
    Ok(crate::engine::mlx::venv_python(root)
        .err()
        .map(|e| Problem::Engine {
            field: "engine",
            text: e.detail(),
        }))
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

    #[test]
    fn the_sign_in_engine_holds_its_own_address_and_every_address() {
        let engine = |host: &str| SignInEngine {
            host: host.into(),
            port: 8080,
            pid: 40,
            windows_creation_time: Some(7),
            preset_id: "p1".into(),
        };
        assert!(holds_address(&engine("127.0.0.1"), "127.0.0.1", 8080));
        assert!(
            holds_address(&engine("LOCALHOST"), "localhost", 8080),
            "hosts compare without ASCII case"
        );
        assert!(
            holds_address(&engine("[::1]"), "::1", 8080),
            "brackets are not part of the host"
        );
        assert!(
            holds_address(&engine("0.0.0.0"), "127.0.0.1", 8080),
            "an engine on every address holds this one"
        );
        assert!(
            holds_address(&engine("127.0.0.1"), "::", 8080),
            "a launch on every address meets the engine"
        );
        assert!(
            !holds_address(&engine("127.0.0.1"), "127.0.0.2", 8080),
            "another address on the same port"
        );
        assert!(
            !holds_address(&engine("127.0.0.1"), "127.0.0.1", 8081),
            "another port"
        );
    }

    #[tokio::test]
    async fn a_check_remembers_a_port_as_free_only_when_it_accepted_nothing() {
        // A child another test forked meanwhile would keep `held` bound after the drop.
        let _no_forks = super::super::FORKS.write().await;
        let setup = Setup::new(SetupReads::fine());
        let (_dir, root) = crate::paths::root_tests::temp_root("setup-free-port");
        let slot = Mutex::new(ServerSlot::default());
        let port = super::super::tests::on_a_free_port(async |port| {
            let held = std::net::TcpListener::bind(("127.0.0.1", port)).ok()?;
            let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/x.gguf", "host": "127.0.0.1", "port": port})).unwrap();
            assert!(
                setup
                    .refusal(&root, &config, &slot, None)
                    .await
                    .unwrap()
                    .is_some(),
                "a taken port is a setup problem"
            );
            assert!(
                !setup.free_at("127.0.0.1", port, Instant::now()),
                "a taken port is not remembered as free"
            );
            drop(held);
            match setup.refusal(&root, &config, &slot, None).await.unwrap() {
                Some(refusal)
                    if refusal
                        .findings
                        .first()
                        .is_some_and(|finding| finding.field == "port") =>
                {
                    None
                }
                refusal => {
                    assert!(refusal.is_none(), "{refusal:?}");
                    Some(port)
                }
            }
        })
        .await;
        assert!(
            setup.free_at("127.0.0.1", port, Instant::now()),
            "a port that accepted nothing is remembered, briefly"
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn an_engine_problem_marks_the_settings_path_only_when_one_is_set() {
        for blank in [None, Some(""), Some("  ")] {
            assert_eq!(engine_field(blank), "engine", "{blank:?}");
        }
        assert_eq!(
            engine_field(Some("C:\\e\\llama-server.exe")),
            "settings/llama_server_path"
        );
    }
}
