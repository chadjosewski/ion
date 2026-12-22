//! Whether the process ion started has ended, for when waiting for it fails.
//! A pid alone proves nothing: once the process is reaped, another one can
//! get the same number.

use tokio::process::Child;

#[cfg(target_os = "linux")]
use crate::commands::server::linux_probe::{process_start, ProcessPin};

/// The process ion started, told apart from a later one with its pid. Read
/// it while the child is still owned and not yet waited for.
pub(crate) struct ProcessIdentity {
    #[cfg(unix)]
    pid: Option<libc::pid_t>,
    /// When the process started, in the system's own units.
    #[cfg(unix)]
    start: Option<u64>,
    #[cfg(target_os = "linux")]
    pin: Option<std::sync::Arc<ProcessPin>>,
}

#[cfg(windows)]
impl ProcessIdentity {
    pub(crate) fn of(_child: &Child) -> Self {
        Self {}
    }

    /// The child's own handle names its process for as long as it is open.
    pub(crate) fn ended(&self, child: &Child) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // No handle: the child was already waited for.
        child.raw_handle().is_none_or(|handle| {
            // SAFETY: `child` owns the handle and is borrowed for the call.
            unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 }
        })
    }
}

#[cfg(unix)]
impl ProcessIdentity {
    pub(crate) fn of(
        child: &Child,
        #[cfg(target_os = "linux")] pin: Option<std::sync::Arc<ProcessPin>>,
    ) -> Self {
        let pid = child.id();
        Self {
            pid: pid.map(|pid| pid as libc::pid_t),
            start: pid.and_then(process_start),
            #[cfg(target_os = "linux")]
            pin,
        }
    }

    /// True only on proof. An unreadable process counts as still running.
    pub(crate) fn ended(&self, _child: &Child) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(pin) = &self.pin {
            return pin.ended();
        }
        let Some(pid) = self.pid else {
            // The child was already waited for.
            return true;
        };
        // SAFETY: signal 0 only checks that the process exists.
        let missing = unsafe { libc::kill(pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        missing
            || waits_to_be_reaped(pid)
            || matches!((self.start, process_start(pid as u32)), (Some(ours), Some(now)) if ours != now)
    }

    /// Sends `signal` after signalling through the child failed with `error`,
    /// if the process is certain to be ours; else gives `error` back.
    pub(crate) fn signal(&self, signal: i32, error: std::io::Error) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        if let Some(pin) = &self.pin {
            return pin.signal(signal);
        }
        // ECHILD: the process was reaped, so its pid may belong to another.
        // After any other error it was not, and the pid is still its own.
        let Some(pid) = self
            .pid
            .filter(|_| error.raw_os_error() != Some(libc::ECHILD) && self.start.is_some())
        else {
            return Err(error);
        };
        if process_start(pid as u32) != self.start {
            return Err(error);
        }
        // A macOS engine leads its own process group.
        // SAFETY: both calls take plain integers.
        let sent = unsafe {
            let group = cfg!(target_os = "macos") && libc::getpgid(pid) == pid;
            libc::kill(if group { -pid } else { pid }, signal)
        };
        if sent == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
}

/// Whether ion's child `pid` has ended and nobody has reaped it, which leaves
/// it its pid. An error is no proof of an end: under a debugger on macOS a
/// live child is another process's for a while.
#[cfg(unix)]
fn waits_to_be_reaped(pid: libc::pid_t) -> bool {
    // SAFETY: an all-zero siginfo_t is valid, and the call only writes to it.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    let asked = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags) } == 0;
    // Still zero while the child runs. SAFETY: filled in for a child.
    asked && unsafe { info.si_pid() } == pid
}

/// The process's start time in microseconds. An ended process has none, also
/// before it is reaped.
#[cfg(target_os = "macos")]
pub(crate) fn process_start(pid: u32) -> Option<u64> {
    // SAFETY: an all-zero proc_bsdinfo is valid, and the call writes at most
    // `size` bytes into it.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info) as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (read == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    async fn sleeper() -> (Child, ProcessIdentity) {
        let _forks = crate::commands::server::FORKS.read().await;
        let child = tokio::process::Command::new("/bin/sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        // Without the pin, as on a system that has none.
        let identity = ProcessIdentity::of(
            &child,
            #[cfg(target_os = "linux")]
            None,
        );
        (child, identity)
    }

    #[tokio::test]
    async fn a_live_process_has_not_ended_and_a_reaped_one_has() {
        let (mut child, identity) = sleeper().await;
        assert!(identity.start.is_some());
        assert!(!identity.ended(&child));
        child.kill().await.unwrap();
        assert!(identity.ended(&child));
    }

    /// It still has its pid until somebody waits for it.
    #[tokio::test]
    async fn a_killed_process_nobody_has_waited_for_has_ended() {
        let (child, identity) = sleeper().await;
        let pid = child.id().unwrap() as libc::pid_t;
        // SAFETY: the test's own child, not waited for yet.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
        let started = std::time::Instant::now();
        while !identity.ended(&child) {
            assert!(started.elapsed().as_secs() < 20, "an ended process");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        // SAFETY: signal 0 only checks that the pid is taken.
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "it was not reaped");
    }

    /// As a server under a debugger on macOS: waiting for it says that ion has
    /// no such child.
    #[tokio::test]
    async fn a_live_process_that_is_no_child_has_not_ended() {
        let (child, _) = sleeper().await;
        // SAFETY: takes nothing and cannot fail.
        let parent = unsafe { libc::getppid() };
        let identity = ProcessIdentity {
            pid: Some(parent),
            start: process_start(parent as u32),
            #[cfg(target_os = "linux")]
            pin: None,
        };
        assert!(!identity.ended(&child));
    }

    #[tokio::test]
    async fn a_recycled_pid_is_neither_ours_nor_signalled() {
        let (mut child, mut identity) = sleeper().await;
        // The live process stands in for a later one with the same pid.
        identity.start = identity.start.map(|start| start + 1);
        assert!(identity.ended(&child));
        let error = || std::io::Error::other("wait failed");
        assert!(identity.signal(libc::SIGKILL, error()).is_err());
        // Nor is the pid of a process somebody else reaped.
        identity.start = identity.start.map(|start| start - 1);
        let reaped = std::io::Error::from_raw_os_error(libc::ECHILD);
        assert!(identity.signal(libc::SIGKILL, reaped).is_err());
        assert!(child.try_wait().unwrap().is_none(), "never signalled");
        // Our own live process is.
        identity.signal(libc::SIGKILL, error()).unwrap();
        assert!(!child.wait().await.unwrap().success());
    }
}
