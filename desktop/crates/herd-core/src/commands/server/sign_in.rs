//! The sign-in task's server, as Home switches from it: the listener on the
//! bound preset's address counts only when its process runs the engine
//! program Settings resolve to, has a readable creation time, was started by
//! the task's launcher, and Task Scheduler reports that launcher as the one
//! running instance of Herd's own task. Anything else on that port is not the
//! sign-in server.
//!
//! Herd recognises it on Windows only. It stops it through Stop task, which
//! signals the per-user stop event, so any other `--serve-preset` launcher
//! this user runs in the same session stops too, and then ends the task
//! through Task Scheduler if it has not stopped. No process is ended by its id.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::launch_policy::ReplacedServer;
use crate::{HerdError, HerdResult};

/// The `server_id` a replacing check gives the sign-in engine. Herd's own
/// slot ids start at 1, so 0 is never a slot server; providers identify the
/// replaced process by its process id and creation time.
pub(crate) const SIGN_IN_SERVER_ID: u64 = 0;
/// How long a stop waits for the engine to exit and its port to be free.
/// Stop task returns once the launcher has left Running; this wait covers
/// the engine and its port.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const SIGN_IN_STOP_WAIT: Duration = Duration::from_secs(10);
/// How long Herd waits for Task Scheduler to name the task's instance.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const SIGN_IN_QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an unread scheduler answer is kept before Herd asks again.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const SIGN_IN_RETRY_AFTER: Duration = Duration::from_secs(30);

#[cfg_attr(not(windows), allow(dead_code))]
const UNREADABLE: &str =
    "Herd could not read the sign-in task's server just now. Check again in a moment.";

#[cfg_attr(not(windows), allow(dead_code))]
fn unreadable() -> HerdError {
    HerdError::internal(UNREADABLE.into())
}

/// The sign-in task's engine, as Herd recognised it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct SignInEngine {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) pid: u32,
    pub(crate) windows_creation_time: Option<u64>,
    pub(crate) preset_id: String,
}

impl SignInEngine {
    /// The engine as the server a launch replaces: its process only. The
    /// launcher keeps no launch record the desktop can read, and one Herd
    /// assembled now could differ from what the launcher started.
    pub(crate) fn replaced(&self) -> ReplacedServer {
        ReplacedServer {
            server_id: SIGN_IN_SERVER_ID,
            pid: Some(self.pid),
            windows_creation_time: self.windows_creation_time,
            record: None,
        }
    }
}

/// The process that started the listening process.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Parent {
    pub(crate) pid: u32,
    pub(crate) birth: Option<u64>,
    pub(crate) image: PathBuf,
}

/// The process listening on the bound preset's address. `parent` is None
/// when it has none Herd can open, or that parent has exited.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Listener {
    pub(crate) pid: u32,
    pub(crate) birth: Option<u64>,
    pub(crate) image: PathBuf,
    pub(crate) parent: Option<Parent>,
}

/// What the sign-in engine runs: the engine program Settings resolve to and
/// the binding's launcher, both canonicalized by the caller, and the
/// desktop's own process id.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Expected<'a> {
    pub(crate) program: &'a Path,
    pub(crate) launcher: &'a Path,
    pub(crate) own_pid: u32,
}

/// The answer kept for one listening process (process id and creation
/// time): `Some(true)` the sign-in engine, `Some(false)` not it, `None` the
/// scheduler could not be read; asked at `asked`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Proof {
    pub(crate) pid: u32,
    pub(crate) birth: u64,
    pub(crate) sign_in: Option<bool>,
    pub(crate) asked: Instant,
}

/// Rules 3 to 5 for `listener`. None when it has no creation time to keep
/// the answer under. A listener that does not run the engine program, or
/// whose parent is not the task's launcher, is not the sign-in engine, and
/// the scheduler is not asked. Otherwise `task_engine` names the task's one
/// running instance (`None` unread, `Some(None)` none or several), and only
/// when that is this parent is `parent_alive` asked, after the scheduler.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn recognise(
    listener: &Listener,
    expected: &Expected,
    now: Instant,
    task_engine: impl FnOnce() -> Option<Option<u32>>,
    parent_alive: impl FnOnce() -> bool,
) -> Option<Proof> {
    let birth = listener.birth?;
    let proof = |sign_in| {
        Some(Proof {
            pid: listener.pid,
            birth,
            sign_in,
            asked: now,
        })
    };
    let launcher = listener.parent.as_ref().filter(|parent| {
        parent.pid != expected.own_pid
            && parent.birth.is_some_and(|started| started <= birth)
            && same_path(&parent.image, expected.launcher)
    });
    let Some(launcher) = launcher.filter(|_| same_path(&listener.image, expected.program)) else {
        return proof(Some(false));
    };
    match task_engine() {
        None => proof(None),
        Some(Some(pid)) if pid == launcher.pid => proof(Some(parent_alive())),
        Some(_) => proof(Some(false)),
    }
}

/// Windows paths compare without ASCII case.
#[cfg_attr(not(windows), allow(dead_code))]
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// The kept answer, when it is for this process id and creation time and
/// either answers or has been unread for less than `SIGN_IN_RETRY_AFTER`;
/// else None, and the caller reads the process again.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn reuse(kept: Option<Proof>, pid: u32, birth: u64, now: Instant) -> Option<Proof> {
    kept.filter(|proof| {
        proof.pid == pid
            && proof.birth == birth
            && (proof.sign_in.is_some()
                || now.saturating_duration_since(proof.asked) < SIGN_IN_RETRY_AFTER)
    })
}

/// Every 100 ms until the engine has `exited` and its port is `free` (true),
/// or until `deadline` passes (false).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) async fn wait_released<F, Fut>(
    deadline: tokio::time::Instant,
    mut exited: impl FnMut() -> bool,
    mut free: F,
) -> bool
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    loop {
        if exited() && free().await {
            return true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100).min(deadline - now)).await;
    }
}

/// The sign-in task's server as Herd recognises it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum SignIn {
    /// This computer's task, with the answer kept for its listening process.
    /// `asking` is held for a whole read, so a poll and a check never ask
    /// the scheduler twice; `proof` is never held across an await.
    System {
        /// Where the binding, presets and settings the reads use live.
        #[cfg_attr(not(windows), allow(dead_code))]
        root: crate::paths::DataRoot,
        proof: std::sync::Mutex<Option<Proof>>,
        asking: tokio::sync::Mutex<()>,
    },
    /// A fixed answer, with no read.
    #[cfg(test)]
    Known(Option<SignInEngine>),
    /// A read that always fails.
    #[cfg(test)]
    Unreadable,
}

impl SignIn {
    pub(crate) fn system(root: crate::paths::DataRoot) -> Self {
        SignIn::System {
            root,
            proof: std::sync::Mutex::new(None),
            asking: tokio::sync::Mutex::new(()),
        }
    }

    #[cfg(test)]
    pub(crate) fn known(engine: Option<SignInEngine>) -> Self {
        SignIn::Known(engine)
    }

    #[cfg(test)]
    pub(crate) fn unreadable() -> Self {
        SignIn::Unreadable
    }

    /// Drops the kept answer.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn forget(&self) {
        match self {
            SignIn::System { proof, .. } => *kept(proof) = None,
            #[cfg(test)]
            SignIn::Known(_) | SignIn::Unreadable => {}
        }
    }

    /// The sign-in engine, when Herd recognises it. `Ok(None)` when there is
    /// nothing to recognise or it is not the sign-in engine; an error when a
    /// read fails or the scheduler's answer is unread.
    pub(crate) async fn current(&self) -> HerdResult<Option<SignInEngine>> {
        match self {
            #[cfg(windows)]
            SignIn::System {
                root,
                proof,
                asking,
            } => {
                let _asking = asking.lock().await;
                let previous = *kept(proof);
                let root = root.clone();
                let (answer, keep) = tokio::task::spawn_blocking(move || {
                    system::read(&root, previous, Instant::now())
                })
                .await
                .map_err(|_| unreadable())?;
                *kept(proof) = keep;
                answer
            }
            #[cfg(not(windows))]
            SignIn::System { .. } => Ok(None),
            #[cfg(test)]
            SignIn::Known(engine) => Ok(engine.clone()),
            #[cfg(test)]
            SignIn::Unreadable => Err(unreadable()),
        }
    }
}

/// The kept answer. It is only a value, so a panic elsewhere leaves it usable.
#[cfg_attr(not(windows), allow(dead_code))]
fn kept(proof: &std::sync::Mutex<Option<Proof>>) -> std::sync::MutexGuard<'_, Option<Proof>> {
    proof
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Ends the sign-in task through the existing Stop task path, whether or not
/// Herd still recognises its engine, then waits up to `SIGN_IN_STOP_WAIT` for
/// the engine it recognised to exit and for the bound preset's port to be
/// free. Only a binding or store that cannot be read stops nothing.
#[cfg(windows)]
pub(crate) async fn stop(root: &crate::paths::DataRoot, sign_in: &SignIn) -> HerdResult<()> {
    use super::windows_probe::ProcessPin;
    use super::{bind_probe, host_port, BindProbe};

    let bound_root = root.clone();
    let bound = tokio::task::spawn_blocking(move || system::bound(&bound_root))
        .await
        .map_err(|_| unreadable())??;
    let address = bound.map(|bound| (bound.host, bound.port));
    // A read that fails pins nothing; the task is stopped all the same.
    let engine = sign_in.current().await.ok().flatten();
    let pin = engine.as_ref().and_then(|engine| {
        ProcessPin::open(engine.pid).filter(|pin| pin.birth() == engine.windows_creation_time)
    });
    crate::commands::settings::stop_autostart_impl(root).await?;
    let address = &address;
    let released = wait_released(
        tokio::time::Instant::now() + SIGN_IN_STOP_WAIT,
        || pin.as_ref().is_none_or(|pin| !pin.running()),
        move || async move {
            match address {
                Some((host, port)) => bind_probe(host, *port).await != BindProbe::InUse,
                None => true,
            }
        },
    )
    .await;
    sign_in.forget();
    if released {
        return Ok(());
    }
    let endpoint = address
        .as_ref()
        .map(|(host, port)| (host.as_str(), *port))
        .or(engine
            .as_ref()
            .map(|engine| (engine.host.as_str(), engine.port)))
        .map_or_else(
            || "its address".to_owned(),
            |(host, port)| host_port(host, port),
        );
    Err(HerdError::conflict(format!(
        "Herd stopped the sign-in task, but {endpoint} is still in use. Check again in a moment."
    )))
}

#[cfg(not(windows))]
pub(crate) async fn stop(_root: &crate::paths::DataRoot, _sign_in: &SignIn) -> HerdResult<()> {
    Err(HerdError::validation("Herd recognises the sign-in task's server only on Windows. Use this platform's auto-start controls instead.".into()))
}

/// The reads behind `current()` and `stop`, each on a blocking thread.
#[cfg(windows)]
mod system {
    use super::super::windows_probe::{listener_owner, parent_pid, ProcessPin};
    use super::*;
    use crate::paths::DataRoot;

    /// The preset Herd's task is bound to (rule 1), and the launcher program
    /// its binding records.
    pub(super) struct Bound {
        pub(super) preset_id: String,
        pub(super) host: String,
        pub(super) port: u16,
        pub(super) launcher: String,
    }

    /// The bound preset, when the binding names one that is still saved.
    pub(super) fn bound(root: &DataRoot) -> HerdResult<Option<Bound>> {
        let Some((preset_id, launcher)) = crate::task::windows::bound_launcher(root)? else {
            return Ok(None);
        };
        let store = crate::commands::presets::list_presets_readonly(root)?;
        Ok(store
            .presets
            .into_iter()
            .find(|preset| preset.id == preset_id)
            .map(|preset| Bound {
                preset_id,
                host: preset.host,
                port: preset.port,
                launcher,
            }))
    }

    /// One read, given the kept answer: the engine, and the answer to keep.
    pub(super) fn read(
        root: &DataRoot,
        mut kept: Option<Proof>,
        now: Instant,
    ) -> (HerdResult<Option<SignInEngine>>, Option<Proof>) {
        let answer = read_kept(root, &mut kept, now);
        (answer, kept)
    }

    fn read_kept(
        root: &DataRoot,
        kept: &mut Option<Proof>,
        now: Instant,
    ) -> HerdResult<Option<SignInEngine>> {
        let Some(bound) = bound(root).map_err(|_| unreadable())? else {
            return Ok(None);
        };
        let Some(pid) = listener_owner(&bound.host, bound.port).map_err(|_| unreadable())? else {
            return Ok(None);
        };
        let Some(pin) = ProcessPin::open(pid) else {
            return Ok(None);
        };
        let Some(birth) = pin.birth() else {
            return Ok(None);
        };
        let proof = match reuse(*kept, pid, birth, now) {
            Some(proof) => proof,
            None => match ask(root, &bound, pid, birth, &pin, now)? {
                Some(proof) => {
                    *kept = Some(proof);
                    proof
                }
                None => return Ok(None),
            },
        };
        match proof.sign_in {
            Some(true) => Ok(Some(SignInEngine {
                host: bound.host,
                port: bound.port,
                pid,
                windows_creation_time: Some(birth),
                preset_id: bound.preset_id,
            })),
            Some(false) => Ok(None),
            None => Err(unreadable()),
        }
    }

    /// Rules 3 to 5 for the listening process `pid`, pinned by `pin`. None
    /// when Settings resolve no engine program.
    fn ask(
        root: &DataRoot,
        bound: &Bound,
        pid: u32,
        birth: u64,
        pin: &ProcessPin,
        now: Instant,
    ) -> HerdResult<Option<Proof>> {
        let image = pin.image().ok_or_else(unreadable)?;
        let settings =
            crate::commands::settings::get_settings_sync(root).map_err(|_| unreadable())?;
        let Some(program) =
            crate::engine::llamacpp::find_llama_server(root, settings.llama_server_path.as_deref())
        else {
            return Ok(None);
        };
        // The parent's pin stays open until the scheduler has answered, so its
        // process id cannot name another process meanwhile.
        let parent = match parent_pid(pid).map_err(|_| unreadable())? {
            Some(parent) => ProcessPin::open(parent)
                .filter(ProcessPin::running)
                .map(|pin| (parent, pin)),
            None => None,
        };
        let parent_seen = match &parent {
            Some((parent, pin)) => Some(Parent {
                pid: *parent,
                birth: pin.birth(),
                image: canonical(&pin.image().ok_or_else(unreadable)?),
            }),
            None => None,
        };
        let listener = Listener {
            pid,
            birth: Some(birth),
            image: canonical(&image),
            parent: parent_seen,
        };
        let (program, launcher) = (canonical(&program), canonical(Path::new(&bound.launcher)));
        let expected = Expected {
            program: &program,
            launcher: &launcher,
            own_pid: std::process::id(),
        };
        Ok(recognise(
            &listener,
            &expected,
            now,
            || crate::task::windows::owned_task_engine(root, SIGN_IN_QUERY_TIMEOUT).ok(),
            || parent.as_ref().is_some_and(|(_, pin)| pin.running()),
        ))
    }

    /// The path canonicalized, or as given when it cannot be. All four paths
    /// go through here, so one that cannot be canonicalized never matches one
    /// that can.
    fn canonical(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_engine_program_started_by_the_running_tasks_launcher_is_the_sign_in_engine() {
        let now = Instant::now();
        let expected = Expected {
            program: Path::new(r"C:\engines\llama-server.exe"),
            launcher: Path::new(r"C:\Apps\Herd\herd.exe"),
            own_pid: 9,
        };
        let launcher = Parent {
            pid: 30,
            birth: Some(5),
            image: PathBuf::from(r"C:\Apps\Herd\herd.exe"),
        };
        let listener = |image: &str, parent: Option<Parent>| Listener {
            pid: 40,
            birth: Some(7),
            image: PathBuf::from(image),
            parent,
        };
        let engine = listener(r"C:\Engines\LLAMA-SERVER.exe", Some(launcher.clone()));
        let proof = |sign_in| {
            Some(Proof {
                pid: 40,
                birth: 7,
                sign_in,
                asked: now,
            })
        };
        let alive = || true;
        let unalive = || -> bool {
            panic!("parent_alive is asked only when the instance is this parent, after the scheduler call")
        };
        assert_eq!(
            recognise(&engine, &expected, now, || Some(Some(30)), alive),
            proof(Some(true)),
            "the task's one running instance is this launcher; paths compare without ASCII case"
        );
        assert_eq!(
            recognise(&engine, &expected, now, || Some(Some(31)), unalive),
            proof(Some(false)),
            "Herd's launcher program started by hand while the task's own launcher, pid 31, runs"
        );
        assert_eq!(recognise(&engine, &expected, now, || Some(None), unalive), proof(Some(false)), "the task is not running, or has not exactly one instance: kept as not the sign-in engine");
        assert_eq!(
            recognise(&engine, &expected, now, || None, unalive),
            proof(None),
            "an unreadable scheduler is kept as unread, for the back-off"
        );
        assert_eq!(
            recognise(&engine, &expected, now, || Some(Some(30)), || false),
            proof(Some(false)),
            "the launcher exited during the scheduler call"
        );
        assert_eq!(
            recognise(
                &listener(
                    r"C:\engines\llama-server.exe",
                    Some(Parent {
                        birth: Some(7),
                        ..launcher.clone()
                    })
                ),
                &expected,
                now,
                || Some(Some(30)),
                alive
            ),
            proof(Some(true)),
            "a parent created at the engine's own tick is no later than it"
        );
        let asked = std::cell::Cell::new(false);
        assert_eq!(
            recognise(
                &engine,
                &expected,
                now,
                || {
                    asked.set(true);
                    Some(Some(30))
                },
                || {
                    assert!(asked.get(), "liveness is read after the scheduler answers");
                    true
                }
            ),
            proof(Some(true))
        );
        let unasked = || -> Option<Option<u32>> {
            panic!("a process that is not the task's engine asks no scheduler")
        };
        let not_it = |listener: Listener, why: &str| {
            assert_eq!(
                recognise(&listener, &expected, now, unasked, unalive),
                proof(Some(false)),
                "{why}"
            )
        };
        not_it(
            listener(r"C:\other\llama-server.exe", Some(launcher.clone())),
            "another program",
        );
        not_it(
            listener(r"C:\engines\llama-server.exe", None),
            "no parent Herd can open",
        );
        not_it(
            listener(
                r"C:\engines\llama-server.exe",
                Some(Parent {
                    image: PathBuf::from(r"C:\Windows\System32\cmd.exe"),
                    ..launcher.clone()
                }),
            ),
            "started by hand from a shell",
        );
        not_it(
            listener(
                r"C:\engines\llama-server.exe",
                Some(Parent {
                    birth: Some(8),
                    ..launcher.clone()
                }),
            ),
            "a parent younger than the engine is a reused process id",
        );
        not_it(
            listener(
                r"C:\engines\llama-server.exe",
                Some(Parent {
                    birth: None,
                    ..launcher.clone()
                }),
            ),
            "a parent with no creation time",
        );
        not_it(
            listener(
                r"C:\engines\llama-server.exe",
                Some(Parent {
                    pid: 9,
                    ..launcher.clone()
                }),
            ),
            "an engine the desktop started is Herd's own server",
        );
        assert_eq!(
            recognise(
                &Listener {
                    birth: None,
                    ..engine.clone()
                },
                &expected,
                now,
                unasked,
                unalive
            ),
            None,
            "no creation time: nothing to keep the answer under"
        );
    }

    #[test]
    fn a_kept_answer_is_reused_and_an_unread_one_only_until_its_back_off() {
        let now = Instant::now();
        let answered = Proof {
            pid: 40,
            birth: 7,
            sign_in: Some(true),
            asked: now,
        };
        let unread = Proof {
            sign_in: None,
            ..answered
        };
        assert_eq!(
            reuse(Some(answered), 40, 7, now + Duration::from_secs(3600)),
            Some(answered),
            "an answer holds for the process"
        );
        assert_eq!(
            reuse(Some(answered), 40, 8, now),
            None,
            "a reused process id is another process"
        );
        assert_eq!(
            reuse(
                Some(unread),
                40,
                7,
                now + SIGN_IN_RETRY_AFTER - Duration::from_secs(1)
            ),
            Some(unread),
            "not asked again before the back-off"
        );
        assert_eq!(
            reuse(Some(unread), 40, 7, now + SIGN_IN_RETRY_AFTER),
            None,
            "asked again after it"
        );
        assert_eq!(reuse(None, 40, 7, now), None);
        assert!(
            SIGN_IN_RETRY_AFTER > SIGN_IN_QUERY_TIMEOUT * 5,
            "a scheduler that does not answer is asked rarely"
        );
    }

    #[test]
    fn a_sign_in_engine_is_replaced_by_its_process_identity_only() {
        let engine = SignInEngine {
            host: "127.0.0.1".into(),
            port: 8080,
            pid: 40,
            windows_creation_time: Some(7),
            preset_id: "p1".into(),
        };
        let replaced = engine.replaced();
        assert_eq!(
            (
                replaced.server_id,
                replaced.pid,
                replaced.windows_creation_time
            ),
            (SIGN_IN_SERVER_ID, Some(40), Some(7))
        );
        assert!(replaced.record.is_none());
        assert_eq!(SIGN_IN_SERVER_ID, 0, "Herd's own slot ids start at 1");
    }

    #[tokio::test]
    async fn the_stop_waits_for_the_engine_and_its_port_within_its_deadline() {
        let soon = || tokio::time::Instant::now() + Duration::from_millis(500);
        let mut polls = 0;
        assert!(
            wait_released(
                soon(),
                || {
                    polls += 1;
                    polls > 2
                },
                || async { true }
            )
            .await,
            "the engine exits on the third poll"
        );
        assert!(
            !wait_released(soon(), || true, || async { false }).await,
            "no pin (nothing recognised at the stop) and a port still held at the deadline"
        );
        assert!(
            !wait_released(soon(), || false, || async { true }).await,
            "an engine that never exits"
        );
        assert!(SIGN_IN_STOP_WAIT > Duration::from_secs(5), "Stop task returns once the launcher has left Running; this wait covers the engine and its port");
    }
}
