//! Platform process helpers. Only inference engines join the lifetime job;
//! diagnostic tools and installers must remain outside it.

use crate::launch_policy::pipeline::Admitted;

#[cfg(all(test, windows))]
pub(crate) mod failed_wait;
pub(crate) mod identity;

/// Marks why an engine attempt ended without creating a child. Failures
/// after spawning carry no such assurance for lifecycle finalization.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotCreated {
    #[error(transparent)]
    Executable(std::io::Error),
    #[cfg(windows)]
    #[error(transparent)]
    RetainedChild(std::io::Error),
    #[cfg(windows)]
    #[error(transparent)]
    Containment(std::io::Error),
}

impl NotCreated {
    fn into_io(self) -> std::io::Error {
        let kind = match &self {
            Self::Executable(error) => error.kind(),
            #[cfg(windows)]
            Self::RetainedChild(error) | Self::Containment(error) => error.kind(),
        };
        std::io::Error::new(kind, self)
    }
}

fn not_created(error: std::io::Error) -> std::io::Error {
    NotCreated::Executable(error).into_io()
}

const MLX_BOOTSTRAP: &str = include_str!("process/macos_parent_watch.py");
/// The exact bootstrap ion v0.1.0 ran (`runpy.run_module("mlx_lm.server")`).
/// An engine it started, from an older launcher or app, can outlive an upgrade.
pub(crate) const MLX_BOOTSTRAP_V0_1_0: &str = include_str!("process/macos_parent_watch_v0_1_0.py");
/// The exact bootstrap ion v0.2.0 ran, before its exit message said "ion".
pub(crate) const MLX_BOOTSTRAP_V0_2_0: &str = include_str!("process/macos_parent_watch_v0_2_0.py");

/// Model deletion also protects MLX launched by ion's same-process bootstrap.
/// Match the real argument shape, never a substring in arbitrary Python code.
pub(crate) fn is_mlx_bootstrap(cmd: &[String]) -> bool {
    let offset = usize::from(cmd.first().is_some_and(|arg| arg != "-u"));
    cmd.get(offset..offset + 4).is_some_and(|args| {
        args[0] == "-u"
            && args[1] == "-c"
            && [MLX_BOOTSTRAP, MLX_BOOTSTRAP_V0_2_0, MLX_BOOTSTRAP_V0_1_0]
                .contains(&args[2].as_str())
            && args[3].parse::<u32>().is_ok_and(|pid| pid > 1)
    })
}

/// The shared desktop/launcher engine boundary. It takes an `Admitted`
/// launch, which only the admission pipeline builds, so no engine starts
/// without passing admission. Diagnostic tools never use it.
pub(crate) async fn spawn_engine(admitted: Admitted) -> std::io::Result<tokio::process::Child> {
    let mut cmd = admitted.into_command();
    cmd.kill_on_drop(true);
    #[cfg(windows)]
    {
        windows::spawn_engine(cmd).await
    }
    #[cfg(target_os = "linux")]
    {
        linux_spawner::spawn(cmd).await
    }
    #[cfg(target_os = "macos")]
    {
        // The MLX bootstrap verifies this group before starting its watcher.
        // It remains the engine PID, with the caller's original stdio intact.
        cmd.process_group(0);
        cmd.spawn().map_err(not_created)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        cmd.spawn().map_err(not_created)
    }
}

/// Signal only a child still owned by this handle. The mutable borrow excludes
/// another waiter: if it exits between try_wait and kill, its unreaped PID cannot
/// be reused. macOS engines additionally own a dedicated process group.
#[cfg(unix)]
pub(crate) fn signal_engine(child: &mut tokio::process::Child, signal: i32) -> std::io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    let pid = child
        .id()
        .ok_or_else(|| std::io::Error::other("engine process identity is unavailable"))?
        as libc::pid_t;
    #[cfg(target_os = "macos")]
    let target = {
        if unsafe { libc::getpgid(pid) } != pid {
            return Err(std::io::Error::other(
                "engine is not the retained process-group leader",
            ));
        }
        -pid
    };
    #[cfg(not(target_os = "macos"))]
    let target = pid;
    if unsafe { libc::kill(target, signal) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error)
    }
}

/// Callers impose their shutdown deadline while retaining the Child on timeout.
/// Kill the Mac engine's group before killing its watcher/leader, then reap it.
pub(crate) async fn kill_engine(child: &mut tokio::process::Child) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    signal_engine(child, libc::SIGKILL)?;
    #[cfg(windows)]
    {
        child.start_kill()?;
        wait_killed(child).await.map(drop)
    }
    #[cfg(not(windows))]
    child.kill().await
}

/// Waits for a killed engine to end; callers impose the deadline. An earlier
/// `wait` may have failed, and tokio's on Windows panics when it is called
/// again after an error, so Windows only polls.
pub(crate) async fn wait_killed(
    child: &mut tokio::process::Child,
) -> std::io::Result<std::process::ExitStatus> {
    #[cfg(windows)]
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    #[cfg(not(windows))]
    child.wait().await
}

#[cfg(any(target_os = "macos", test))]
pub(crate) mod macos {
    /// Executed by the configured Python interpreter before importing MLX.
    /// No new guardian PID, public CLI mode, or stdin lifetime is introduced.
    pub(crate) fn python_bootstrap_args() -> Vec<std::ffi::OsString> {
        [
            "-u".into(),
            "-c".into(),
            super::MLX_BOOTSTRAP.into(),
            std::process::id().to_string().into(),
        ]
        .into()
    }

    #[test]
    fn bootstrap_preserves_the_parent_identity_without_shell_expansion() {
        let args = python_bootstrap_args();
        assert_eq!(args.len(), 4);
        assert_eq!(args[0], "-u");
        assert_eq!(args[1], "-c");
        assert_eq!(args[3].to_string_lossy(), std::process::id().to_string());
        assert!(args[2].to_string_lossy().contains("runpy.run_module"));
        // The brand is lowercase, also in the message a changed parent prints.
        assert!(!args[2].to_string_lossy().contains("Ion"));
        let mut command = vec!["python3".into()];
        command.extend(args.iter().map(|arg| arg.to_string_lossy().into_owned()));
        assert!(super::is_mlx_bootstrap(&command));
        let mut misplaced = vec!["python3".into(), "unrelated.py".into()];
        misplaced.extend(command[1..].iter().cloned());
        assert!(!super::is_mlx_bootstrap(&misplaced));
        command[3] = "print('mlx_lm.server')".into();
        assert!(!super::is_mlx_bootstrap(&command));
    }

    #[test]
    fn the_v0_1_0_bootstrap_is_still_recognised() {
        let old = super::MLX_BOOTSTRAP_V0_1_0;
        // .gitattributes keeps it LF, byte for byte as v0.1.0 passed it.
        assert!(!old.contains('\r'));
        assert!(old.contains("runpy.run_module(\"mlx_lm.server\""));
        assert_ne!(old, super::MLX_BOOTSTRAP);
        let command = [
            "/venv/bin/python3",
            "-u",
            "-c",
            old,
            "4242",
            "--model",
            "/m/dir",
        ]
        .map(String::from);
        assert!(super::is_mlx_bootstrap(&command));
        let mut edited = command.clone();
        edited[3] = old.replacen("mlx_lm.server", "mlx_lm.other", 1);
        assert!(!super::is_mlx_bootstrap(&edited));
    }

    #[test]
    fn the_v0_2_0_bootstrap_is_still_recognised() {
        let old = super::MLX_BOOTSTRAP_V0_2_0;
        // .gitattributes keeps it LF, byte for byte as v0.2.0 passed it.
        assert!(!old.contains('\r'));
        assert!(old.contains("Ion parent/group identity"));
        assert!(old.contains("runpy.run_module(\"mlx_lm\""));
        assert_ne!(old, super::MLX_BOOTSTRAP);
        assert_ne!(old, super::MLX_BOOTSTRAP_V0_1_0);
        let command = ["python", "-u", "-c", old, "4242", "--model", "/m"].map(String::from);
        assert!(super::is_mlx_bootstrap(&command));
        let mut edited = command.clone();
        edited[3] = old.replacen("Ion parent", "Ion Parent", 1);
        assert!(!super::is_mlx_bootstrap(&edited));
    }
}

#[cfg(windows)]
pub(crate) fn hide_console(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Outside Windows a child opens no console window, so there is nothing to
/// hide.
#[cfg(not(windows))]
pub(crate) fn hide_console(_cmd: &mut std::process::Command) {}

/// Resolve an inbox tool without searching the working directory or PATH.
#[cfg(windows)]
#[allow(dead_code)] // Used by the GPU/key/task probes in subsequent milestones.
pub(crate) fn system32(name: &str) -> std::io::Result<std::path::PathBuf> {
    let root = std::env::var_os("SystemRoot").ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "SystemRoot is not set")
    })?;
    system32_under(std::path::Path::new(&root), std::path::Path::new(name))
}

#[cfg(windows)]
fn system32_under(
    root: &std::path::Path,
    name: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    use std::path::Component;
    if !root.is_absolute()
        || name.as_os_str().is_empty()
        || name
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "SystemRoot must be absolute and the tool must be a relative path without traversal",
        ));
    }
    Ok(root.join("System32").join(name))
}

#[cfg(windows)]
pub(crate) mod windows {
    use std::future::Future;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::pin::Pin;
    use std::ptr;
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use tokio::process::{Child, Command};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    struct Job(OwnedHandle);

    impl Job {
        fn new() -> io::Result<Self> {
            // An unnamed job with null security attributes has a non-inheritable
            // handle. ion owns the only handle; child processes never receive it.
            let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if handle.is_null() {
                return Err(os_error("CreateJobObjectW"));
            }
            // SAFETY: CreateJobObjectW returned a new valid handle owned by us.
            let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the handle is live; the pointer and size describe this
            // fully initialized structure for the duration of the call.
            let ok = unsafe {
                SetInformationJobObject(
                    job.0.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                )
            };
            if ok == 0 {
                return Err(os_error("SetInformationJobObject"));
            }
            Ok(job)
        }

        fn assign(&self, child: &Child) -> io::Result<()> {
            let process = child
                .raw_handle()
                .ok_or_else(|| io::Error::other("engine exited before Job Object assignment"))?;
            // SAFETY: both handles remain owned and live during this call.
            if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) } == 0 {
                return Err(os_error("AssignProcessToJobObject"));
            }
            Ok(())
        }
    }

    fn os_error(operation: &str) -> io::Error {
        let error = io::Error::last_os_error();
        io::Error::new(error.kind(), format!("{operation}: {error}"))
    }

    static ENGINE_JOB: OnceLock<Job> = OnceLock::new();
    static JOB_INIT: Mutex<()> = Mutex::new(());
    // Serialize engine spawning and retain any uncontained child whose exit
    // cannot be confirmed. Cancellation releases the lock, not the child.
    static FAILED_ENGINE: tokio::sync::Mutex<Option<Child>> = tokio::sync::Mutex::const_new(None);
    const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

    fn get_or_create_job<'a>(
        slot: &'a OnceLock<Job>,
        lock: &Mutex<()>,
        create: impl FnOnce() -> io::Result<Job>,
    ) -> io::Result<&'a Job> {
        if let Some(job) = slot.get() {
            return Ok(job);
        }
        let _initializing = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = slot.get() {
            return Ok(job);
        }
        // Do not cache a failure: a later Start can retry. No child is assigned
        // until initialization returns the winning, process-lifetime handle.
        let job = create()?;
        Ok(slot.get_or_init(|| job))
    }

    /// The OS closes the static job handle even when ion is force-killed or
    /// aborts without running Rust destructors. Never assign ion itself.
    pub(super) async fn spawn_engine(cmd: Command) -> io::Result<Child> {
        let mut failed = FAILED_ENGINE.lock().await;
        ensure_cleanup_finished(&mut failed)?;
        let job = get_or_create_job(&ENGINE_JOB, &JOB_INIT, Job::new)
            .map_err(|error| super::NotCreated::Containment(error).into_io())?;
        spawn_assigned(cmd, |child| job.assign(child), &mut failed).await
    }

    async fn spawn_assigned(
        cmd: Command,
        assign: impl FnOnce(&Child) -> io::Result<()>,
        failed: &mut Option<Child>,
    ) -> io::Result<Child> {
        spawn_with_cleanup(cmd, assign, failed, CLEANUP_TIMEOUT, |child| {
            Box::pin(child.kill())
        })
        .await
    }

    fn ensure_cleanup_finished(failed: &mut Option<Child>) -> io::Result<()> {
        let Some(child) = failed.as_mut() else {
            return Ok(());
        };
        let pid = child
            .id()
            .map(|pid| pid.to_string())
            .unwrap_or_else(|| "unknown".into());
        let detail = match child.try_wait() {
            Ok(Some(_)) => {
                *failed = None;
                return Ok(());
            }
            Ok(None) => "is still running".to_owned(),
            Err(error) => format!("has an unconfirmed exit ({error})"),
        };
        Err(super::NotCreated::RetainedChild(io::Error::other(format!(
            "cannot start another engine: uncontained process PID {pid} {detail}; stop that process and retry Start"
        ))).into_io())
    }

    type CleanupFuture<'a> = Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>>;

    async fn spawn_with_cleanup(
        mut cmd: Command,
        assign: impl FnOnce(&Child) -> io::Result<()>,
        failed: &mut Option<Child>,
        limit: Duration,
        cleanup: impl for<'a> FnOnce(&'a mut Child) -> CleanupFuture<'a>,
    ) -> io::Result<Child> {
        ensure_cleanup_finished(failed)?;
        super::hide_console(cmd.as_std_mut());
        // Also protect callers other than the GUI and cancellation during cleanup.
        cmd.kill_on_drop(true);
        let child = cmd.spawn().map_err(super::not_created)?;
        // This intentionally follows D-01.8's direct-engine spawn/assign design.
        // An engine spawning descendants before assignment needs suspended spawn.
        if let Err(error) = assign(&child) {
            // Retain ownership BEFORE awaiting: even cancellation during kill()
            // must leave future Starts blocked until exit is confirmed.
            *failed = Some(child);
            let cleanup = tokio::time::timeout(limit, cleanup(failed.as_mut().unwrap())).await;
            let cleanup_detail = match cleanup {
                Ok(Ok(())) => "child cleanup completed".to_owned(),
                Ok(Err(cleanup)) => format!("child cleanup failed: {cleanup}"),
                Err(_) => format!("child cleanup timed out after {} ms", limit.as_millis()),
            };
            let state = match ensure_cleanup_finished(failed) {
                Ok(()) => "child exit confirmed".to_owned(),
                Err(pending) => pending.to_string(),
            };
            return Err(io::Error::new(
                error.kind(),
                format!("engine containment failed: {error}; {cleanup_detail}; {state}"),
            ));
        }
        Ok(child)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{Read, Write};
        use std::process::Stdio;
        use std::time::Duration;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Console::GetConsoleWindow;
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        };

        const FIXTURE: &str = "process::windows::tests::job_child_fixture";
        const ROLE: &str = "ION_PROCESS_TEST_ROLE";

        fn fixture(role: &str) -> std::process::Command {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", FIXTURE, "--nocapture"])
                .env(ROLE, role)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            super::super::hide_console(&mut cmd);
            cmd
        }

        // Invoked in a separate test process; a normal test run does nothing.
        #[test]
        fn job_child_fixture() {
            let Ok(role) = std::env::var(ROLE) else {
                return;
            };
            match role.as_str() {
                "console" => {
                    // SAFETY: GetConsoleWindow takes no pointers or owned handles.
                    println!(
                        "ION_CONSOLE_HIDDEN={}",
                        unsafe { GetConsoleWindow() }.is_null()
                    );
                }
                "tree" => {
                    // The parent releases us only after assigning our process.
                    let mut gate = [0];
                    std::io::stdin().read_exact(&mut gate).unwrap();
                    let mut cmd = fixture("wait");
                    cmd.stdin(Stdio::null()).stdout(Stdio::null());
                    let mut leaf = cmd.spawn().unwrap();
                    println!("ION_LEAF={}", leaf.id());
                    std::io::stdout().flush().unwrap();
                    leaf.wait().unwrap();
                }
                "supervisor-managed" | "supervisor-unmanaged" => {
                    // Wait until the outer test's cleanup job owns this fixture.
                    let mut gate = [0];
                    std::io::stdin().read_exact(&mut gate).unwrap();
                    tokio::runtime::Runtime::new().unwrap().block_on(async {
                        let mut cmd = Command::from(fixture("wait"));
                        cmd.stdin(Stdio::null()).stdout(Stdio::null());
                        let mut engine = if role == "supervisor-managed" {
                            // The production static job, not the local test Job.
                            spawn_engine(cmd).await.unwrap()
                        } else {
                            cmd.kill_on_drop(true).spawn().unwrap()
                        };
                        println!("ION_ENGINE={}", engine.id().unwrap());
                        std::io::stdout().flush().unwrap();
                        engine.wait().await.unwrap();
                    });
                }
                "wait" => std::thread::sleep(Duration::from_secs(30)),
                _ => panic!("unknown fixture role"),
            }
        }

        fn observe_process(pid: u32) -> OwnedHandle {
            // SAFETY: opening a non-inheritable handle to our own test child.
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    pid,
                )
            };
            assert!(!handle.is_null(), "{}", io::Error::last_os_error());
            // SAFETY: successful OpenProcess transfers a new owned handle to us.
            unsafe { OwnedHandle::from_raw_handle(handle) }
        }

        fn assert_alive_in_job(process: &OwnedHandle, job: &Job) {
            // SAFETY: both RAII handles are live, and member is valid output storage.
            unsafe {
                assert_eq!(
                    WaitForSingleObject(process.as_raw_handle(), 0),
                    WAIT_TIMEOUT
                );
                let mut member = 0;
                assert_ne!(
                    IsProcessInJob(process.as_raw_handle(), job.0.as_raw_handle(), &mut member),
                    0
                );
                assert_ne!(member, 0);
            }
        }

        #[tokio::test]
        async fn closing_job_ends_child_and_descendant() {
            let job = Job::new().unwrap();
            let mut failed = None;
            let mut child = spawn_assigned(
                fixture("tree").into(),
                |child| job.assign(child),
                &mut failed,
            )
            .await
            .unwrap();
            let parent = observe_process(child.id().unwrap());
            assert_alive_in_job(&parent, &job);
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"go\n")
                .await
                .unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let leaf_pid = tokio::time::timeout(Duration::from_secs(10), async {
                while let Some(line) = lines.next_line().await.unwrap() {
                    if let Some(pid) = line.strip_prefix("ION_LEAF=") {
                        return pid.parse::<u32>().unwrap();
                    }
                }
                panic!("fixture exited without creating its descendant");
            })
            .await
            .unwrap();
            let leaf = observe_process(leaf_pid);
            assert_alive_in_job(&leaf, &job);
            drop(job);
            tokio::time::timeout(Duration::from_secs(5), child.wait())
                .await
                .unwrap()
                .unwrap();
            // Job closure can report exit code zero. Process termination, not
            // its numeric status, is the invariant under test.
            // SAFETY: independent observation handles remain open after exit.
            assert_eq!(
                unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) },
                WAIT_OBJECT_0
            );
            assert_eq!(
                unsafe { WaitForSingleObject(leaf.as_raw_handle(), 5_000) },
                WAIT_OBJECT_0
            );
        }

        #[tokio::test]
        async fn failed_assignment_kills_and_reaps_the_child() {
            let mut observed = None;
            let mut failed = None;
            let error = spawn_assigned(
                fixture("wait").into(),
                |child| {
                    observed = Some(observe_process(child.id().unwrap()));
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "injected assignment failure",
                    ))
                },
                &mut failed,
            )
            .await
            .unwrap_err();
            assert!(failed.is_none());
            assert!(error.to_string().contains("injected assignment failure"));
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            // SAFETY: this handle was opened while the real child was alive.
            assert_eq!(
                unsafe { WaitForSingleObject(observed.unwrap().as_raw_handle(), 0) },
                WAIT_OBJECT_0
            );
        }

        #[tokio::test]
        async fn failed_or_timed_out_cleanup_blocks_start_until_exit_is_confirmed() {
            for timeout in [false, true] {
                let mut failed = None;
                let error = spawn_with_cleanup(
                    fixture("wait").into(),
                    |_| {
                        Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "assignment denied",
                        ))
                    },
                    &mut failed,
                    Duration::from_millis(20),
                    move |_| {
                        Box::pin(async move {
                            if timeout {
                                std::future::pending().await
                            } else {
                                Err(io::Error::other("cleanup denied"))
                            }
                        })
                    },
                )
                .await
                .unwrap_err();
                assert!(error.to_string().contains("assignment denied"));
                assert!(error.to_string().contains(if timeout {
                    "timed out"
                } else {
                    "cleanup denied"
                }));
                let pid = failed.as_ref().unwrap().id().unwrap();
                let observed = observe_process(pid);
                assert_eq!(
                    unsafe { WaitForSingleObject(observed.as_raw_handle(), 0) },
                    WAIT_TIMEOUT
                );
                let blocked = spawn_assigned(
                    Command::new("ion-llm-test-no-such-binary"),
                    |_| panic!("a blocked Start must never reach assignment"),
                    &mut failed,
                )
                .await
                .unwrap_err();
                assert!(matches!(
                    blocked
                        .get_ref()
                        .and_then(|cause| cause.downcast_ref::<super::super::NotCreated>()),
                    Some(super::super::NotCreated::RetainedChild(_))
                ));
                assert!(blocked.to_string().contains(&format!("PID {pid}")));
                assert!(blocked.to_string().contains("retry Start"));
                failed.as_mut().unwrap().kill().await.unwrap();
                ensure_cleanup_finished(&mut failed).unwrap();
                assert!(failed.is_none());
                assert_eq!(
                    unsafe { WaitForSingleObject(observed.as_raw_handle(), 0) },
                    WAIT_OBJECT_0
                );
            }
        }

        #[tokio::test]
        async fn cancelled_assignment_cleanup_retains_the_child() {
            let mut failed = None;
            let outcome = tokio::time::timeout(
                Duration::from_millis(20),
                spawn_with_cleanup(
                    fixture("wait").into(),
                    |_| Err(io::Error::other("assignment denied")),
                    &mut failed,
                    Duration::from_secs(5),
                    |_| Box::pin(std::future::pending()),
                ),
            )
            .await;
            assert!(outcome.is_err());
            assert!(ensure_cleanup_finished(&mut failed).is_err());
            failed.as_mut().unwrap().kill().await.unwrap();
            ensure_cleanup_finished(&mut failed).unwrap();
            assert!(failed.is_none());
        }

        #[tokio::test]
        async fn static_job_ends_engine_on_supervisor_hard_kill_with_negative_control() {
            for managed in [false, true] {
                // This outer job is solely scoped test cleanup. It stays open
                // through the assertions, including the negative control.
                let cleanup = Job::new().unwrap();
                let mut failed = None;
                let role = if managed {
                    "supervisor-managed"
                } else {
                    "supervisor-unmanaged"
                };
                let mut supervisor = spawn_assigned(
                    fixture(role).into(),
                    |child| cleanup.assign(child),
                    &mut failed,
                )
                .await
                .unwrap();
                supervisor
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(b"go\n")
                    .await
                    .unwrap();
                let mut lines = BufReader::new(supervisor.stdout.take().unwrap()).lines();
                let engine_pid = tokio::time::timeout(Duration::from_secs(10), async {
                    while let Some(line) = lines.next_line().await.unwrap() {
                        if let Some(pid) = line.strip_prefix("ION_ENGINE=") {
                            return pid.parse::<u32>().unwrap();
                        }
                    }
                    panic!("supervisor exited without reporting its engine");
                })
                .await
                .unwrap();
                let engine = observe_process(engine_pid);
                assert_alive_in_job(&engine, &cleanup);
                // Tokio kills only this process (TerminateProcess), not its tree.
                tokio::time::timeout(Duration::from_secs(5), supervisor.kill())
                    .await
                    .unwrap()
                    .unwrap();
                // SAFETY: the independent engine handle is live in both cases.
                let state = unsafe {
                    WaitForSingleObject(engine.as_raw_handle(), if managed { 5_000 } else { 250 })
                };
                assert_eq!(
                    state,
                    if managed { WAIT_OBJECT_0 } else { WAIT_TIMEOUT },
                    "managed={managed}"
                );
                // Explicitly end only our test tree, including the surviving
                // unmanaged engine. Drop also runs if an assertion panics.
                drop(cleanup);
                assert_eq!(
                    unsafe { WaitForSingleObject(engine.as_raw_handle(), 5_000) },
                    WAIT_OBJECT_0
                );
            }
        }

        #[test]
        fn job_creation_failure_can_be_retried() {
            let slot = OnceLock::new();
            let lock = Mutex::new(());
            assert!(get_or_create_job(&slot, &lock, || Err(io::Error::other(
                "injected creation failure"
            )))
            .is_err());
            assert!(slot.get().is_none());
            let job = get_or_create_job(&slot, &lock, Job::new).unwrap();
            let reused =
                get_or_create_job(&slot, &lock, || panic!("job already initialized")).unwrap();
            assert!(std::ptr::eq(job, reused));
        }

        #[tokio::test]
        async fn hidden_tokio_child_has_no_console() {
            let output = Command::from(fixture("console")).output().await.unwrap();
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("ION_CONSOLE_HIDDEN=true"));
        }

        #[test]
        fn helper_commands_are_hidden_captured_and_timed_out() {
            let mut cmd = fixture("console");
            // Remove the fixture's flag so run_with_timeout must add it itself.
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0);
            let output =
                crate::commands::system::run_with_timeout(&mut cmd, Duration::from_secs(10))
                    .unwrap()
                    .unwrap();
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("ION_CONSOLE_HIDDEN=true"));
            let began = std::time::Instant::now();
            assert!(crate::commands::system::run_with_timeout(
                &mut fixture("wait"),
                Duration::from_millis(100)
            )
            .unwrap()
            .is_none());
            assert!(began.elapsed() < Duration::from_secs(5));
        }

        #[test]
        fn system_tools_resolve_only_beneath_system32() {
            use std::path::Path;
            let root = Path::new(r"C:\Windows");
            assert_eq!(
                super::super::system32_under(root, Path::new("schtasks.exe")).unwrap(),
                root.join(r"System32\schtasks.exe")
            );
            assert_eq!(
                super::super::system32_under(
                    root,
                    Path::new(r"WindowsPowerShell\v1.0\powershell.exe")
                )
                .unwrap(),
                root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
            );
            for name in [
                "",
                r"..\evil.exe",
                r"C:\evil.exe",
                r"\evil.exe",
                r"C:evil.exe",
            ] {
                assert!(
                    super::super::system32_under(root, Path::new(name)).is_err(),
                    "{name}"
                );
            }
            assert!(
                super::super::system32_under(Path::new("Windows"), Path::new("schtasks.exe"))
                    .is_err()
            );
            assert!(super::super::system32("schtasks.exe")
                .unwrap()
                .is_absolute());
        }
    }
}

/// Linux: the server gets PR_SET_PDEATHSIG, so it also dies when ion dies
/// without running its exit handler (crash, panic=abort, kill -9). prctl(2)
/// sends that signal when the *thread* that forked the child exits, so every
/// server is forked on one thread that lives as long as ion, never on a tokio
/// worker or blocking-pool thread, which can exit while the server runs.
#[cfg(target_os = "linux")]
pub(crate) mod linux_spawner {
    use std::ffi::{c_int, c_ulong};
    use std::io;
    use std::sync::{mpsc, OnceLock};
    use tokio::process::{Child, Command};
    use tokio::runtime::Handle;
    use tokio::sync::oneshot;

    // Minimal libc shim — avoid adding the libc crate for two calls.
    extern "C" {
        fn prctl(option: c_int, ...) -> c_int;
        fn getppid() -> c_int;
    }
    const PR_SET_PDEATHSIG: c_int = 1;
    const ESRCH: i32 = 3;

    type Job = (Command, Handle, oneshot::Sender<io::Result<Child>>);

    static SPAWNER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

    pub(super) async fn spawn(mut cmd: Command) -> io::Result<Child> {
        set_death_signal(cmd.as_std_mut());
        let gone = || io::Error::other("server spawner thread is gone");
        let (reply_tx, reply_rx) = oneshot::channel();
        spawner()?
            .send((cmd, Handle::current(), reply_tx))
            .map_err(|_| gone())?;
        reply_rx.await.map_err(|_| gone())?
    }

    fn spawner() -> io::Result<&'static mpsc::Sender<Job>> {
        if let Some(tx) = SPAWNER.get() {
            return Ok(tx);
        }
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("ion-llm-spawner".into())
            .spawn(move || {
                for (mut cmd, runtime, reply) in rx {
                    // tokio registers the child's pipes and reaper with the
                    // runtime current on the spawning thread: the caller's.
                    let _runtime = runtime.enter();
                    let _ = reply.send(cmd.spawn().map_err(super::not_created));
                }
            })?;
        Ok(SPAWNER.get_or_init(|| tx))
    }

    /// Have the kernel SIGKILL the child once the thread that forks it exits.
    /// SIGKILL because nobody is left to escalate if a SIGTERM were ignored.
    pub(crate) fn set_death_signal(cmd: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        let parent = std::process::id() as c_int;
        // Runs in the forked child before exec: async-signal-safe calls only.
        let hook = move || -> io::Result<()> {
            unsafe {
                if prctl(PR_SET_PDEATHSIG, 9 as c_ulong) != 0 {
                    return Err(io::Error::last_os_error());
                }
                // ion died before prctl took effect: no signal will come.
                if getppid() != parent {
                    return Err(io::Error::from_raw_os_error(ESRCH));
                }
            }
            Ok(())
        };
        unsafe {
            cmd.pre_exec(hook);
        }
    }
}
