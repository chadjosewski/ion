//! The per-user stop event of the Windows preset launcher.
//!
//! A launcher creates `Local\HerdLauncherStop-<user SID>` in its session
//! namespace, owned by the user, with a protected DACL whose one entry grants
//! that user SYNCHRONIZE, READ_CONTROL and EVENT_MODIFY_STATE. Stop task
//! signals it; every launcher of the user in that session then stops. The
//! event is manual reset and never reset, so a signalled object lives only as
//! long as a handle to it: `signal` closes its handle before returning, and a
//! watch thread drops its handle right after forwarding the stop. An existing
//! event is used only when its owner and DACL are exactly the ones a launcher
//! creates.
use std::ffi::c_void;
use std::mem::offset_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    GetLastError, LocalFree, SetLastError, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, HANDLE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    EqualSid, GetAce, GetLengthSid, GetSecurityDescriptorControl, IsValidAcl, IsValidSid,
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PSID, SE_DACL_PRESENT, SE_DACL_PROTECTED,
};
use windows_sys::Win32::System::Threading::{
    CreateEventExW, CreateEventW, OpenEventW, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject, CREATE_EVENT_MANUAL_RESET, INFINITE,
};

use crate::engine_key::{CurrentUser, Descriptor};
use crate::{HerdError, HerdResult};

pub(crate) const NAME_PREFIX: &str = r"Local\HerdLauncherStop-";
/// SYNCHRONIZE | READ_CONTROL | EVENT_MODIFY_STATE: the launcher's handle and the one ACE.
pub(crate) const LAUNCHER_ACCESS: u32 = 0x0012_0002;
/// READ_CONTROL | EVENT_MODIFY_STATE: the signalling handle.
pub(crate) const SIGNAL_ACCESS: u32 = 0x0002_0002;

const ACCESS_ALLOWED_ACE_KIND: u8 = 0; // ACCESS_ALLOWED_ACE_TYPE in winnt.h.
const SIGNALLED_RETRY_WAIT: Duration = Duration::from_secs(1);

fn windows_error(operation: &str, code: u32) -> HerdError {
    // Never include the SID or the event name in an error.
    HerdError::internal(format!(
        "{operation} failed (Windows error {code}). Check the current user's Windows session and retry."
    ))
}

fn last_error(operation: &str) -> HerdError {
    windows_error(operation, unsafe { GetLastError() })
}

fn untrusted() -> HerdError {
    HerdError::conflict(
        "Another process owns or controls the Herd launcher stop event. Close the conflicting process or sign out and back in, then retry.".into(),
    )
}

fn wide(name: &str) -> HerdResult<Vec<u16>> {
    let mut value: Vec<u16> = name.encode_utf16().collect();
    if value.contains(&0) {
        return Err(HerdError::validation(
            "A launcher stop event name cannot contain a null character. Remove it and retry."
                .into(),
        ));
    }
    value.push(0);
    Ok(value)
}

pub(crate) fn event_name(sid: &str) -> String {
    format!("{NAME_PREFIX}{sid}")
}

pub(crate) fn event_sddl(sid: &str) -> String {
    format!("O:{sid}D:P(A;;0x120002;;;{sid})")
}

pub(crate) fn current_event_name() -> HerdResult<String> {
    Ok(event_name(&CurrentUser::get()?.sid_text()?))
}

pub(crate) struct StopEvent(OwnedHandle);

impl StopEvent {
    /// Creates this user's stop event, or opens the existing one when it is
    /// exactly the event a launcher creates. Never resets it.
    pub(crate) fn create(name: &str) -> HerdResult<StopEvent> {
        let user = CurrentUser::get()?;
        let descriptor = Descriptor::from_sddl(&event_sddl(&user.sid_text()?))?;
        let name = wide(name)?;
        if let Some(event) = Self::create_once(&name, &descriptor, &user)? {
            return Ok(event);
        }
        // The signalled handle is closed; give the stop that is still being
        // delivered time to release the object, then try once more.
        std::thread::sleep(SIGNALLED_RETRY_WAIT);
        Self::create_once(&name, &descriptor, &user)?.ok_or_else(|| {
            HerdError::conflict(
                "A launcher stop is still in progress. Wait for it to finish, then retry.".into(),
            )
        })
    }

    /// `None` when an existing event is still signalled.
    fn create_once(
        name: &[u16],
        descriptor: &Descriptor,
        user: &CurrentUser,
    ) -> HerdResult<Option<StopEvent>> {
        let attributes = descriptor.attributes();
        unsafe { SetLastError(0) };
        // Not CreateEventW: on an existing object it asks for EVENT_ALL_ACCESS,
        // which this DACL denies.
        let raw = unsafe {
            CreateEventExW(
                &attributes,
                name.as_ptr(),
                CREATE_EVENT_MANUAL_RESET,
                LAUNCHER_ACCESS,
            )
        };
        let code = unsafe { GetLastError() };
        if raw.is_null() {
            return Err(windows_error("creating the stop event", code));
        }
        let event = StopEvent(unsafe { OwnedHandle::from_raw_handle(raw) });
        if code == ERROR_ALREADY_EXISTS {
            if !trusted_event(event.0.as_raw_handle(), user)? {
                return Err(untrusted());
            }
            if unsafe { WaitForSingleObject(event.0.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
                return Ok(None);
            }
        }
        Ok(Some(event))
    }

    /// Forwards a signal of this event to `stop` from a dedicated thread.
    pub(crate) fn watch(self, stop: tokio::sync::watch::Sender<bool>) -> HerdResult<StopWatch> {
        let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
        if raw.is_null() {
            return Err(last_error("creating the watch quit event"));
        }
        let quit = unsafe { OwnedHandle::from_raw_handle(raw) };
        // A raw HANDLE is not Send; only its value crosses to the thread, and
        // `StopWatch` keeps the handle open until the thread has been joined.
        let quit_value = quit.as_raw_handle() as usize;
        let event = self;
        let thread = std::thread::Builder::new()
            .name("herd-launcher-stop".into())
            .spawn(move || {
                let event = event;
                let handles = [event.0.as_raw_handle() as HANDLE, quit_value as HANDLE];
                let woken = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                if woken == WAIT_OBJECT_0 {
                    let _ = stop.send(true);
                }
                // Returning drops the event handle at once.
            })
            .map_err(|error| {
                HerdError::internal(format!(
                    "Cannot start the launcher stop watch thread: {error}. Reopen Herd and retry."
                ))
            })?;
        Ok(StopWatch {
            quit,
            thread: Some(thread),
        })
    }

    #[cfg(test)]
    pub(crate) fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

pub(crate) struct StopWatch {
    quit: OwnedHandle,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for StopWatch {
    fn drop(&mut self) {
        unsafe { SetEvent(self.quit.as_raw_handle()) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signalled {
    Sent,
    NoLauncher,
}

/// Signals this user's launchers in the session through `name`. The handle is
/// closed before this returns.
pub(crate) fn signal(name: &str) -> HerdResult<Signalled> {
    let user = CurrentUser::get()?;
    let name = wide(name)?;
    let raw = unsafe { OpenEventW(SIGNAL_ACCESS, 0, name.as_ptr()) };
    if raw.is_null() {
        let code = unsafe { GetLastError() };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(Signalled::NoLauncher);
        }
        return Err(windows_error("opening the stop event", code));
    }
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    if !trusted_event(event.as_raw_handle(), &user)? {
        return Err(untrusted());
    }
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        return Err(last_error("signalling the stop event"));
    }
    Ok(Signalled::Sent)
}

struct SecurityDescriptor(*mut c_void);
impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

/// True only for the exact descriptor `create` gives: owner the user, DACL protected,
/// one ACCESS_ALLOWED ACE (flags 0) for the user with mask LAUNCHER_ACCESS.
//
// These checks, and the `SecurityDescriptor` guard above, repeat `validate_acl`
// and `LocalAllocation` in `engine_key/windows.rs`. The two differ on purpose:
// this one reads a kernel object, requires the exact mask and answers with a
// bool; that one reads a file, tests the read bit and names the failed stage.
// A correction to the descriptor or ACE bounds checks in one belongs in the
// other.
fn trusted_event(handle: HANDLE, user: &CurrentUser) -> HerdResult<bool> {
    let mut owner = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(windows_error("reading the stop event security", status));
    }
    let _descriptor = SecurityDescriptor(descriptor);
    let mut control = 0;
    let mut revision = 0;
    if descriptor.is_null()
        || unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0
        || control & (SE_DACL_PRESENT | SE_DACL_PROTECTED) != (SE_DACL_PRESENT | SE_DACL_PROTECTED)
        || owner.is_null()
        || unsafe { IsValidSid(owner) } == 0
        || unsafe { EqualSid(owner, user.sid()) } == 0
        || dacl.is_null()
        || unsafe { IsValidAcl(dacl) } == 0
        || unsafe { (*dacl).AceCount } != 1
    {
        return Ok(false);
    }
    let mut raw_ace = null_mut();
    if unsafe { GetAce(dacl, 0, &mut raw_ace) } == 0 || raw_ace.is_null() {
        return Ok(false);
    }
    let sid_offset = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
    let header = unsafe { &*raw_ace.cast::<ACE_HEADER>() };
    if header.AceType != ACCESS_ALLOWED_ACE_KIND
        || header.AceFlags != 0
        || (header.AceSize as usize) < sid_offset + 8
    {
        return Ok(false);
    }
    let ace = unsafe { &*raw_ace.cast::<ACCESS_ALLOWED_ACE>() };
    if ace.Mask != LAUNCHER_ACCESS {
        return Ok(false);
    }
    let sid: PSID = unsafe { raw_ace.cast::<u8>().add(sid_offset).cast() };
    // A SID has an eight-byte header followed by DWORD subauthorities. Bound
    // that variable payload before asking the native SID helpers to inspect it.
    let sid_bytes = 8 + unsafe { *sid.cast::<u8>().add(1) } as usize * 4;
    Ok(sid_offset + sid_bytes <= ace.Header.AceSize as usize
        && unsafe { IsValidSid(sid) } != 0
        && sid_offset + unsafe { GetLengthSid(sid) } as usize <= ace.Header.AceSize as usize
        && unsafe { EqualSid(sid, user.sid()) } != 0)
}

#[cfg(test)]
pub(crate) fn test_event_name() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        r"Local\HerdLauncherStopTest-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_error_stop_event_validation_and_ownership() {
        let invalid_name = wide("synthetic-private-event\0").unwrap_err();
        let value = serde_json::to_value(invalid_name).unwrap();
        assert_eq!(value["error"]["code"], "validation.failed");
        assert!(!value.to_string().contains("synthetic-private-event"));
        let value = serde_json::to_value(untrusted()).unwrap();
        assert_eq!(value["error"]["code"], "conflict");
        assert_eq!(value["error"]["retryable"], true);
    }

    #[test]
    fn the_stop_event_is_session_local_and_named_for_one_user() {
        assert_eq!(
            event_name("S-1-5-21-1-2-3-1001"),
            r"Local\HerdLauncherStop-S-1-5-21-1-2-3-1001"
        );
        assert!(!event_name("S-1-5-21-1-2-3-1001").starts_with(r"Global\"));
        assert_eq!(
            event_sddl("S-1-5-21-1-2-3-1001"),
            "O:S-1-5-21-1-2-3-1001D:P(A;;0x120002;;;S-1-5-21-1-2-3-1001)"
        );
        assert_eq!((LAUNCHER_ACCESS, SIGNAL_ACCESS), (0x0012_0002, 0x0002_0002));
        let sid = crate::engine_key::CurrentUser::get()
            .unwrap()
            .sid_text()
            .unwrap();
        assert_eq!(
            current_event_name().unwrap(),
            format!(r"Local\HerdLauncherStop-{sid}")
        );
        assert!(!test_event_name().starts_with(NAME_PREFIX));
    }

    #[test]
    fn signalling_without_a_launcher_finds_none() {
        assert_eq!(signal(&test_event_name()).unwrap(), Signalled::NoLauncher);
    }

    #[test]
    fn the_event_is_owned_by_and_granted_only_to_the_current_user() {
        use windows_sys::Win32::{Foundation::LocalFree, Security::Authorization::*, Security::*};
        let user = crate::engine_key::CurrentUser::get().unwrap();
        let event = StopEvent::create(&test_event_name()).unwrap();
        let (mut owner, mut dacl, mut sd) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let status = unsafe {
            GetSecurityInfo(
                event.raw(),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut sd,
            )
        };
        assert_eq!(status, 0);
        assert_ne!(unsafe { EqualSid(owner, user.sid()) }, 0);
        let (mut control, mut revision) = (0u16, 0u32);
        assert_ne!(
            unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) },
            0
        );
        assert_eq!(
            control & (SE_DACL_PRESENT | SE_DACL_PROTECTED),
            SE_DACL_PRESENT | SE_DACL_PROTECTED
        );
        assert_eq!(unsafe { (*dacl).AceCount }, 1);
        let mut ace = std::ptr::null_mut();
        assert_ne!(unsafe { GetAce(dacl, 0, &mut ace) }, 0);
        let ace = ace as *const ACCESS_ALLOWED_ACE;
        assert_eq!(
            unsafe { ((*ace).Header.AceType, (*ace).Header.AceFlags, (*ace).Mask) },
            (0, 0, 0x0012_0002)
        );
        assert_ne!(
            unsafe { EqualSid(std::ptr::addr_of!((*ace).SidStart) as PSID, user.sid()) },
            0
        );
        unsafe { LocalFree(sd as _) };
    }

    #[tokio::test]
    async fn a_signal_reaches_the_launcher_stop_channel() {
        let name = test_event_name();
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let _watch = StopEvent::create(&name).unwrap().watch(tx.clone()).unwrap();
        assert_eq!(signal(&name).unwrap(), Signalled::Sent);
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            rx.wait_for(|stopped| *stopped),
        )
        .await
        .unwrap()
        .unwrap();
    }

    #[test]
    fn dropping_the_watch_ends_its_thread_without_a_stop() {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let watch = StopEvent::create(&test_event_name())
            .unwrap()
            .watch(tx.clone())
            .unwrap();
        let started = std::time::Instant::now();
        drop(watch);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(!*rx.borrow());
    }

    #[tokio::test]
    async fn a_second_launcher_of_the_same_user_shares_the_event() {
        let name = test_event_name();
        let (first_tx, mut first) = tokio::sync::watch::channel(false);
        let (second_tx, mut second) = tokio::sync::watch::channel(false);
        let _a = StopEvent::create(&name)
            .unwrap()
            .watch(first_tx.clone())
            .unwrap();
        let _b = StopEvent::create(&name)
            .unwrap()
            .watch(second_tx.clone())
            .unwrap();
        assert_eq!(signal(&name).unwrap(), Signalled::Sent);
        for rx in [&mut first, &mut second] {
            tokio::time::timeout(std::time::Duration::from_secs(2), rx.wait_for(|s| *s))
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[test]
    fn an_event_that_denies_the_user_is_refused_not_used() {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Threading::{CreateEventExW, CREATE_EVENT_MANUAL_RESET};
        let name = test_event_name();
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let empty = crate::engine_key::Descriptor::from_sddl("D:P").unwrap();
        // The creator gets its handle; every later open meets an empty DACL.
        let raw = unsafe {
            CreateEventExW(
                &empty.attributes(),
                wide.as_ptr(),
                CREATE_EVENT_MANUAL_RESET,
                0x001F_0003,
            )
        };
        assert!(!raw.is_null());
        let _blocker = unsafe { OwnedHandle::from_raw_handle(raw) };
        assert!(StopEvent::create(&name).is_err());
        assert!(signal(&name).is_err()); // neither Sent nor NoLauncher
    }

    #[test]
    fn an_event_with_a_broader_dacl_is_refused() {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Threading::{CreateEventExW, CREATE_EVENT_MANUAL_RESET};
        let name = test_event_name();
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // Owned by this user, but every account may signal it.
        let sid = crate::engine_key::CurrentUser::get()
            .unwrap()
            .sid_text()
            .unwrap();
        // An explicit owner: in an elevated shell the default owner can be a group, which would stop at the owner check.
        let broad =
            crate::engine_key::Descriptor::from_sddl(&format!("O:{sid}D:P(A;;GA;;;WD)")).unwrap();
        let raw = unsafe {
            CreateEventExW(
                &broad.attributes(),
                wide.as_ptr(),
                CREATE_EVENT_MANUAL_RESET,
                0x001F_0003,
            )
        };
        assert!(!raw.is_null());
        let _squatter = unsafe { OwnedHandle::from_raw_handle(raw) };
        assert!(StopEvent::create(&name).is_err());
        assert!(signal(&name).is_err());
    }

    #[test]
    fn an_event_that_differs_in_one_part_of_its_descriptor_is_refused() {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Threading::{CreateEventExW, CREATE_EVENT_MANUAL_RESET};
        let sid = crate::engine_key::CurrentUser::get()
            .unwrap()
            .sid_text()
            .unwrap();
        // Each descriptor has this user as owner and differs from the launcher's in one part.
        for (part, sddl) in [
            ("trustee", format!("O:{sid}D:P(A;;0x120002;;;WD)")),
            ("mask", format!("O:{sid}D:P(A;;0x1F0003;;;{sid})")),
            (
                "entry count",
                format!("O:{sid}D:P(A;;0x120002;;;{sid})(A;;0x120002;;;WD)"),
            ),
            ("protection", format!("O:{sid}D:(A;;0x120002;;;{sid})")),
            ("ACE flags", format!("O:{sid}D:P(A;CI;0x120002;;;{sid})")),
        ] {
            let name = test_event_name();
            let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            let descriptor = crate::engine_key::Descriptor::from_sddl(&sddl).unwrap();
            let raw = unsafe {
                CreateEventExW(
                    &descriptor.attributes(),
                    wide.as_ptr(),
                    CREATE_EVENT_MANUAL_RESET,
                    0x001F_0003,
                )
            };
            assert!(!raw.is_null(), "{part}");
            let _squatter = unsafe { OwnedHandle::from_raw_handle(raw) };
            assert!(StopEvent::create(&name).is_err(), "create: {part}");
            assert!(signal(&name).is_err(), "signal: {part}");
        }
    }

    #[test]
    fn an_event_still_signalled_after_the_retry_wait_is_refused() {
        use windows_sys::Win32::{
            Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject,
        };
        let name = test_event_name();
        // A launcher that has not yet dropped its handle keeps the signalled object alive.
        let held = StopEvent::create(&name).unwrap();
        assert_eq!(signal(&name).unwrap(), Signalled::Sent);
        let started = std::time::Instant::now();
        assert!(StopEvent::create(&name).is_err());
        assert!(started.elapsed() >= SIGNALLED_RETRY_WAIT);
        // The holder lets go during the retry wait: the second attempt creates a new object.
        let holder = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(held);
        });
        let again = StopEvent::create(&name).unwrap();
        holder.join().unwrap();
        assert_eq!(unsafe { WaitForSingleObject(again.raw(), 0) }, WAIT_TIMEOUT);
    }

    #[test]
    fn an_event_created_after_a_completed_stop_is_unsignalled() {
        use windows_sys::Win32::{
            Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject,
        };
        let name = test_event_name();
        let (tx, rx) = tokio::sync::watch::channel(false);
        let watch = StopEvent::create(&name).unwrap().watch(tx).unwrap();
        assert_eq!(signal(&name).unwrap(), Signalled::Sent);
        let started = std::time::Instant::now();
        while !*rx.borrow() {
            assert!(started.elapsed() < std::time::Duration::from_secs(2));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        drop(watch);
        let again = StopEvent::create(&name).unwrap();
        assert_eq!(unsafe { WaitForSingleObject(again.raw(), 0) }, WAIT_TIMEOUT);
    }

    #[test]
    fn signal_holds_no_handle_after_return() {
        use windows_sys::Win32::{
            Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject,
        };
        let name = test_event_name();
        let first = StopEvent::create(&name).unwrap();
        assert_eq!(signal(&name).unwrap(), Signalled::Sent);
        drop(first);
        // Had `signal` kept its handle, the signalled object would survive and this create would fail.
        let again = StopEvent::create(&name).unwrap();
        assert_eq!(unsafe { WaitForSingleObject(again.raw(), 0) }, WAIT_TIMEOUT);
    }
}
