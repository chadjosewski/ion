//! Separate diagnostic containment. Never uses the inference lifetime job.
use super::*;
use std::{
    fs::File,
    io::{Read, Write},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    process::{Child, Command, Stdio},
    ptr,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS, INVALID_HANDLE_VALUE},
    System::{
        Console::{GetStdHandle, STD_OUTPUT_HANDLE},
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        },
        Threading::GetCurrentProcess,
    },
};
const DEADLINE: Duration = Duration::from_secs(3);
const CLEANUP: Duration = Duration::from_secs(2);
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;
const GO: &[u8; 8] = b"HDVOC1\r\n";
extern "C" {
    fn herd_draft_vocab_check(server: *const u16, target: *const u16, draft: *const u16) -> u32;
}

struct Job(OwnedHandle);
impl Job {
    fn new() -> Option<Self> {
        // The parent owns the only non-inheritable handle.
        let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if raw.is_null() {
            return None;
        }
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        limits.ProcessMemoryLimit = MEMORY_LIMIT;
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        (ok != 0).then_some(job)
    }
    fn assign(&self, child: &Child) -> bool {
        unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) != 0 }
    }
    fn empty(&self) -> bool {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
                ptr::null_mut(),
            ) != 0
                && info.ActiveProcesses == 0
        }
    }
}
struct Running {
    child: Child,
    job: Job,
    cleaned: bool,
    cleanup_attempted: bool,
}
impl Running {
    fn cleanup(&mut self) -> bool {
        if self.cleanup_attempted {
            return self.cleaned;
        }
        self.cleanup_attempted = true;
        // Direct kill also covers a child whose job assignment failed, still waiting for GO.
        unsafe {
            TerminateJobObject(self.job.0.as_raw_handle(), 2);
        }
        let _ = self.child.kill();
        let until = Instant::now() + CLEANUP;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) && self.job.empty() {
                self.cleaned = true;
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if !self.cleanup_attempted {
            let _ = self.cleanup();
        }
    }
}
fn capture(pipe: impl Read + Send + 'static) -> Receiver<std::io::Result<Vec<u8>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe
            .take((OUTPUT_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = tx.send(result);
    });
    rx
}
fn collect(
    rx: &Receiver<std::io::Result<Vec<u8>>>,
    result: &mut Option<Vec<u8>>,
) -> Result<(), Reason> {
    if result.is_some() {
        return Ok(());
    }
    match rx.try_recv() {
        Ok(Ok(bytes)) if bytes.len() <= OUTPUT_LIMIT => {
            *result = Some(bytes);
            Ok(())
        }
        Ok(Ok(_)) => Err(Reason::OutputLimit),
        Ok(Err(_)) | Err(TryRecvError::Disconnected) => Err(Reason::Process),
        Err(TryRecvError::Empty) => Ok(()),
    }
}
/// Trusted app startup precedes assignment. No native/model work runs before GO.
fn run(
    command: &mut Command,
    timeout: Duration,
    assign: impl FnOnce(&Job, &Child) -> bool,
) -> Outcome {
    let until = Instant::now() + timeout;
    let Some(job) = Job::new() else {
        return Outcome::Unavailable(Reason::Containment);
    };
    crate::process::hide_console(command);
    let Ok(child) = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return Outcome::Unavailable(Reason::Process);
    };
    let mut running = Running {
        child,
        job,
        cleaned: false,
        cleanup_attempted: false,
    };
    let result = (|| {
        if !assign(&running.job, &running.child) {
            return Outcome::Unavailable(Reason::Containment);
        }
        if Instant::now() >= until {
            return Outcome::Unavailable(Reason::Deadline);
        }
        let stdout = capture(running.child.stdout.take().unwrap());
        let stderr = capture(running.child.stderr.take().unwrap());
        let mut input = running.child.stdin.take().unwrap();
        if input.write_all(GO).is_err() {
            return Outcome::Unavailable(Reason::Handshake);
        }
        drop(input);
        let (mut out, mut err) = (None, None);
        loop {
            if Instant::now() >= until {
                return Outcome::Unavailable(Reason::Deadline);
            }
            if let Err(reason) = collect(&stdout, &mut out).and_then(|_| collect(&stderr, &mut err))
            {
                return Outcome::Unavailable(reason);
            }
            match running.child.try_wait() {
                Ok(Some(status)) if out.is_some() && err.is_some() => {
                    return decode(out.as_ref().unwrap(), err.as_ref().unwrap(), status.code())
                }
                Err(_) => return Outcome::Unavailable(Reason::Process),
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    })();
    if running.cleanup() {
        result
    } else {
        Outcome::Unavailable(Reason::Cleanup)
    }
}
pub(super) fn compare(server: &Path, target: &Path, draft: &Path) -> Outcome {
    let Ok(executable) = std::env::current_exe() else {
        return Outcome::Unavailable(Reason::Process);
    };
    run(
        Command::new(executable)
            .arg(WORKER_MODE)
            .arg(server)
            .arg(target)
            .arg(draft),
        DEADLINE,
        Job::assign,
    )
}
fn immediate_job_is_bounded() -> bool {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // NULL queries the immediate job, including in a nested-job hierarchy.
    let ok = unsafe {
        QueryInformationJobObject(
            ptr::null_mut(),
            JobObjectExtendedLimitInformation,
            (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
            ptr::null_mut(),
        )
    };
    let required = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    ok != 0
        && limits.BasicLimitInformation.LimitFlags & required == required
        && limits.ProcessMemoryLimit > 0
        && limits.ProcessMemoryLimit <= MEMORY_LIMIT
}
fn handshake() -> bool {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut gate = [0; GO.len()];
        let valid = std::io::stdin().read_exact(&mut gate).is_ok() && &gate == GO;
        let _ = tx.send(valid);
    });
    rx.recv_timeout(DEADLINE).unwrap_or(false) && immediate_job_is_bounded()
}
fn worker(paths: [OsString; 3]) -> Outcome {
    if !handshake() {
        return Outcome::Unavailable(Reason::Handshake);
    }
    let words: Vec<Vec<u16>> = paths
        .iter()
        .map(|p| p.encode_wide().chain(Some(0)).collect())
        .collect();
    if words.iter().any(|word| word[..word.len() - 1].contains(&0)) {
        return Outcome::Unavailable(Reason::Arguments);
    }
    // Only the gated worker enters native code. These owned UTF16 arrays outlive the exception-contained ABI call.
    match unsafe { herd_draft_vocab_check(words[0].as_ptr(), words[1].as_ptr(), words[2].as_ptr()) }
    {
        0 => Outcome::Compatible,
        1 => Outcome::Incompatible,
        2 => Outcome::Unavailable(Reason::LibraryIdentity),
        3 => Outcome::Unavailable(Reason::Model),
        _ => Outcome::Unavailable(Reason::Runtime),
    }
}
fn output_handle() -> Option<File> {
    let mut copy = ptr::null_mut();
    unsafe {
        let source = GetStdHandle(STD_OUTPUT_HANDLE);
        if source.is_null() || source == INVALID_HANDLE_VALUE {
            return None;
        }
        if DuplicateHandle(
            GetCurrentProcess(),
            source,
            GetCurrentProcess(),
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        ) == 0
        {
            return None;
        }
        Some(File::from_raw_handle(copy))
    }
}
pub(super) fn dispatch(selected: Mode) -> i32 {
    // Keep the inherited pipe independent of native CRT/standard-handle redirection.
    let Some(mut output) = output_handle() else {
        return 2;
    };
    let outcome = match selected {
        Mode::Invalid => Outcome::Unavailable(Reason::Arguments),
        Mode::Check(paths) => super::compare(
            Path::new(&paths[0]),
            Path::new(&paths[1]),
            Path::new(&paths[2]),
        ),
        Mode::Worker(paths) => worker(paths),
    };
    if output.write_all(&outcome.bytes()).is_err() {
        return 2;
    }
    outcome.code()
}
#[cfg(test)]
mod tests {
    use super::*;
    /// For runs that must not end by the deadline: PowerShell alone can take
    /// longer than DEADLINE to start on a busy machine.
    const PATIENT: Duration = Duration::from_secs(60);
    fn shell(script: &str) -> Command {
        let mut command = Command::new(
            crate::process::system32("WindowsPowerShell/v1.0/powershell.exe").unwrap(),
        );
        command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
        command
    }
    #[test]
    fn bounded_parent_rejects_timeout_output_and_assignment_without_native_work() {
        let mut sleeping = shell("$null=[Console]::In.ReadLine(); Start-Sleep -Seconds 10");
        assert_eq!(
            run(&mut sleeping, Duration::from_millis(700), Job::assign),
            Outcome::Unavailable(Reason::Deadline)
        );
        let mut oversized =
            shell("$null=[Console]::In.ReadLine(); [Console]::Out.Write(('x'*5000))");
        assert_eq!(
            run(&mut oversized, PATIENT, Job::assign),
            Outcome::Unavailable(Reason::OutputLimit)
        );
        let marker = std::env::temp_dir().join(format!(
            "ion-llm-draft-gate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reply = String::from_utf8(Outcome::Compatible.bytes()).unwrap();
        let script = format!("if ([Console]::In.ReadLine() -ne 'HDVOC1') {{ exit 2 }}; [IO.File]::WriteAllText($env:ION_DRAFT_TEST_MARKER, 'entered'); [Console]::Out.Write('{reply}')");
        let mut blocked = shell(&script);
        blocked.env("ION_DRAFT_TEST_MARKER", &marker);
        assert_eq!(
            run(&mut blocked, PATIENT, |_, _| false),
            Outcome::Unavailable(Reason::Containment)
        );
        assert!(
            !marker.exists(),
            "assignment failure released the work gate"
        );
        let mut allowed = shell(&script);
        allowed.env("ION_DRAFT_TEST_MARKER", &marker);
        assert_eq!(run(&mut allowed, PATIENT, Job::assign), Outcome::Compatible);
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), "entered");
        std::fs::remove_file(marker).unwrap();
    }
    #[test]
    fn separate_job_applies_memory_limit_and_kills_owned_child_on_drop() {
        let job = Job::new().unwrap();
        let mut command = shell("Start-Sleep -Seconds 20");
        crate::process::hide_console(&mut command);
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(job.assign(&child));
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        assert_ne!(
            unsafe {
                QueryInformationJobObject(
                    job.0.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                    ptr::null_mut(),
                )
            },
            0
        );
        assert_eq!(limits.ProcessMemoryLimit, MEMORY_LIMIT);
        drop(job);
        let until = Instant::now() + CLEANUP;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "child survived job closure");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
