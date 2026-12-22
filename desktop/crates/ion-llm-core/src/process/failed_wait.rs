//! Tests only: brings tokio's own `Child::wait` on Windows to fail, after
//! which another call of it panics.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::time::Duration;

use tokio::process::Child;
use windows_sys::Win32::Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Runs the test `name` again in a process of its own, where no other test
/// opens handles, and gives false; true in that process.
pub(crate) fn isolated(name: &str) -> bool {
    const ISOLATED: &str = "ION_FAILED_WAIT_TEST";
    if std::env::var(ISOLATED).as_deref() == Ok(name) {
        return true;
    }
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", name, "--nocapture"])
        .env(ISOLATED, name);
    super::hide_console(&mut command);
    let output = command.output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

/// The full handle of a child whose process has ended and whose own handle
/// may no longer be waited on.
pub(crate) struct Unreadable(OwnedHandle);

fn duplicate(handle: RawHandle, access: Option<u32>) -> RawHandle {
    let mut copy = std::ptr::null_mut();
    let options = if access.is_none() {
        DUPLICATE_SAME_ACCESS
    } else {
        0
    };
    // SAFETY: `handle` is live and `copy` is valid output storage.
    let ok = unsafe {
        let ion = GetCurrentProcess();
        DuplicateHandle(ion, handle, ion, &mut copy, access.unwrap_or(0), 0, options)
    };
    assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
    copy
}

impl Unreadable {
    /// Ends the child's process so that the next `wait` gives an error.
    pub(crate) async fn end(child: &mut Child) -> Self {
        // tokio registers its wait while the handle still allows it.
        let waiting = tokio::time::timeout(Duration::from_millis(50), child.wait()).await;
        assert!(waiting.is_err(), "the child runs");
        let own = child.raw_handle().unwrap();
        // SAFETY: a new handle that nothing else owns.
        let full = Self(unsafe { OwnedHandle::from_raw_handle(duplicate(own, None)) });
        full.put(child, Some(PROCESS_QUERY_LIMITED_INFORMATION));
        // SAFETY: the full handle is live.
        unsafe {
            assert_ne!(TerminateProcess(full.0.as_raw_handle(), 1), 0);
            assert_eq!(WaitForSingleObject(full.0.as_raw_handle(), 5_000), 0);
        }
        full
    }

    /// The child's status can be read again, as after a passing error.
    pub(crate) fn restore(&self, child: &Child) {
        self.put(child, None);
    }

    /// Puts a handle with `access` where the child has its own.
    fn put(&self, child: &Child, access: Option<u32>) {
        let place = child.raw_handle().unwrap();
        // SAFETY: the same value is a live handle again before the child is
        // used; `isolated` keeps other tests from taking it meanwhile.
        assert_ne!(unsafe { CloseHandle(place) }, 0);
        // Windows gives freed values out again; the others stay open.
        assert!(
            (0..4096).any(|_| duplicate(self.0.as_raw_handle(), access) == place),
            "the child's handle value was not given out again"
        );
    }
}
