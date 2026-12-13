//! Reads this computer's launch policy file on Windows. Neither the file nor
//! a folder above it may be a reparse point, each of them must have an owner
//! Herd trusts, and no access rule on any of them may let another account
//! replace the policy. Errors name their reason, never a SID.

use std::ffi::{c_void, OsString};
use std::fs::File;
use std::io::Read;
use std::mem::offset_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    GetLastError, LocalFree, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetSecurityInfo, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetAce, GetLengthSid, IsValidAcl, IsValidSid, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileInformationByHandle, GetFileType, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK, OPEN_EXISTING, READ_CONTROL,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use super::acl_rules::{object_problem, AceView, ALLOWED, TRUSTED_SIDS, WRITABLE};
use super::{parse_policy, MachinePolicy, MAX_POLICY_BYTES};

/// The longest folder path Herd accepts from Windows, in UTF-16 units.
const MAX_FOLDER: usize = 32_768;

/// A buffer that Windows allocated with LocalAlloc.
struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

/// A buffer that Windows allocated with CoTaskMemAlloc.
struct TaskAllocation(*mut c_void);

impl Drop for TaskAllocation {
    fn drop(&mut self) {
        // CoTaskMemFree ignores a null pointer.
        unsafe { CoTaskMemFree(self.0) };
    }
}

/// The Program Files folder, from Windows' known folders. Standard users
/// cannot create anything in it. Herd itself never reads the ProgramFiles or
/// SystemDrive variables, which any user can change. Whether
/// SHGetKnownFolderPath follows a changed process environment is not
/// verified yet: the maintainer checks it on Windows before release.
pub(super) fn program_files() -> Result<PathBuf, String> {
    let mut raw: *mut u16 = null_mut();
    let status = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_ProgramFiles,
            KF_FLAG_DEFAULT as u32,
            null_mut(),
            &mut raw,
        )
    };
    // The caller frees the buffer whether or not the call succeeded.
    let _buffer = TaskAllocation(raw.cast());
    if status < 0 || raw.is_null() {
        return Err(format!(
            "Windows did not report the Program Files folder (error {:#010x})",
            status as u32
        ));
    }
    let mut length = 0;
    while length < MAX_FOLDER && unsafe { *raw.add(length) } != 0 {
        length += 1;
    }
    if length == MAX_FOLDER {
        return Err("Windows reported a Program Files folder path that is too long".into());
    }
    let name = unsafe { std::slice::from_raw_parts(raw, length) };
    Ok(PathBuf::from(OsString::from_wide(name)))
}

fn wide(path: &Path) -> Result<Vec<u16>, String> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err("the policy path holds a null character".into());
    }
    value.push(0);
    Ok(value)
}

/// The accounts in `TRUSTED_SIDS`, as SIDs.
struct Trusted(Vec<LocalAllocation>);

impl Trusted {
    fn new() -> Result<Trusted, String> {
        let mut sids = Vec::with_capacity(TRUSTED_SIDS.len());
        for text in TRUSTED_SIDS {
            let name: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            let mut sid: PSID = null_mut();
            if unsafe { ConvertStringSidToSidW(name.as_ptr(), &mut sid) } == 0 {
                let code = unsafe { GetLastError() };
                return Err(format!(
                    "Windows cannot read the accounts Herd trusts (error {code})"
                ));
            }
            sids.push(LocalAllocation(sid));
        }
        Ok(Trusted(sids))
    }

    /// Whether `sid`, which the caller has validated, is one of them.
    fn contains(&self, sid: PSID) -> bool {
        self.0
            .iter()
            .any(|known| unsafe { EqualSid(known.0, sid) } != 0)
    }
}

/// What Windows knows about the file or folder behind `handle`. A handle
/// that is not on a disk, or that is a reparse point, is refused.
fn information(handle: HANDLE, subject: &str) -> Result<BY_HANDLE_FILE_INFORMATION, String> {
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK {
        return Err(format!("{subject} is not on a disk"));
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("Windows cannot inspect {subject} (error {code})"));
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(format!("{subject} is a reparse point"));
    }
    Ok(info)
}

/// `subject` with `problem`, one of `ace_problem`'s texts, as a sentence.
fn sentence(subject: &str, problem: &str) -> String {
    if problem == WRITABLE {
        format!("{subject} is {problem}")
    } else {
        format!("{subject} {problem}")
    }
}

/// Checks the owner and the access rules of the file or folder behind
/// `handle` with `object_problem`. The first problem is the error.
fn check_security(
    handle: HANDLE,
    subject: &str,
    is_directory: bool,
    trusted: &Trusted,
) -> Result<(), String> {
    let mut owner: PSID = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(format!(
            "Windows cannot read the access rules of {subject} (error {status})"
        ));
    }
    // The owner and the DACL point into the descriptor, which this frees.
    let _descriptor = LocalAllocation(descriptor);
    let owner_trusted =
        !owner.is_null() && unsafe { IsValidSid(owner) } != 0 && trusted.contains(owner);
    // A null DACL means the object has none.
    let aces = (!dacl.is_null()).then(|| dacl_aces(dacl, trusted));
    match object_problem(owner_trusted, aces.as_deref(), is_directory) {
        Some(problem) => Err(sentence(subject, problem)),
        None => Ok(()),
    }
}

/// The rules in `dacl`, in order, as `object_problem` judges them. Reading
/// stops at a rule `GetAce` cannot return, which ends the list as
/// `Unreadable`.
fn dacl_aces(dacl: *mut ACL, trusted: &Trusted) -> Vec<AceView> {
    if unsafe { IsValidAcl(dacl) } == 0 {
        return vec![AceView::Unreadable];
    }
    let count = unsafe { (*dacl).AceCount };
    let mut aces = Vec::with_capacity(usize::from(count));
    for index in 0..u32::from(count) {
        let mut raw: *mut c_void = null_mut();
        if unsafe { GetAce(dacl, index, &mut raw) } == 0 || raw.is_null() {
            aces.push(AceView::Unreadable);
            break;
        }
        let header = unsafe { std::ptr::read_unaligned(raw.cast::<ACE_HEADER>()) };
        let (ace_type, flags) = (header.AceType, header.AceFlags);
        aces.push(if ace_type == ALLOWED {
            match allowed_ace(raw, header.AceSize, trusted) {
                Some((is_trusted, mask)) => AceView::Rule {
                    ace_type,
                    flags,
                    trusted: is_trusted,
                    mask,
                },
                None => AceView::Unreadable,
            }
        } else {
            // ace_problem judges every other kind by its type and flags.
            AceView::Rule {
                ace_type,
                flags,
                trusted: false,
                mask: 0,
            }
        });
    }
    aces
}

/// Whether an allow ACE's account is one Herd trusts, and the ACE's access
/// mask. None when the ACE, `size` bytes long, is too short for its SID or
/// the SID is malformed.
fn allowed_ace(raw: *mut c_void, size: u16, trusted: &Trusted) -> Option<(bool, u32)> {
    let size = usize::from(size);
    let sid_offset = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
    // A SID has an eight-byte header followed by a DWORD per subauthority.
    // Bound that payload before the native SID helpers read it.
    if size < sid_offset + 8 {
        return None;
    }
    let base = raw.cast::<u8>();
    let mask = unsafe {
        std::ptr::read_unaligned(base.add(offset_of!(ACCESS_ALLOWED_ACE, Mask)).cast::<u32>())
    };
    let sid: PSID = unsafe { base.add(sid_offset).cast() };
    let sid_bytes = 8 + usize::from(unsafe { *base.add(sid_offset + 1) }) * 4;
    if sid_offset + sid_bytes > size
        || unsafe { IsValidSid(sid) } == 0
        || sid_offset + unsafe { GetLengthSid(sid) } as usize > size
    {
        return None;
    }
    Some((trusted.contains(sid), mask))
}

/// Checks one folder above the policy file: not a reparse point, an owner
/// Herd trusts, and no access rule that lets another account delete or
/// rename what it holds.
fn check_folder(folder: &Path, trusted: &Trusted) -> Result<(), String> {
    let subject = format!("the folder {}", folder.display());
    let name = wide(folder)?;
    // Herd relies on the folder's access rules, not on holding it, so it
    // shares the folder fully: another program's open handle is no reason
    // to refuse.
    let raw = unsafe {
        CreateFileW(
            name.as_ptr(),
            READ_CONTROL | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        return Err(format!("{subject} cannot be opened (Windows error {code})"));
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let info = information(handle.as_raw_handle(), &subject)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(format!("{subject} is not a folder"));
    }
    check_security(handle.as_raw_handle(), &subject, true, trusted)
}

/// Reads the policy file at `path`. A missing file is `Absent`. Neither the
/// file nor a folder above it may be a reparse point, and each of them must
/// pass `object_problem`: an owner in `TRUSTED_SIDS`, and access rules that
/// pass `ace_problem`. The first problem is the error.
pub(crate) fn read_policy_windows(path: &Path) -> Result<MachinePolicy, String> {
    let trusted = Trusted::new()?;
    let name = wide(path)?;
    // FILE_FLAG_OPEN_REPARSE_POINT opens a reparse point itself, which the
    // checks below refuse, instead of what it points to.
    let raw = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_GENERIC_READ | READ_CONTROL,
            FILE_SHARE_READ,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        return if code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND {
            Ok(MachinePolicy::Absent)
        } else {
            Err(format!("the file cannot be opened (Windows error {code})"))
        };
    }
    let file = unsafe { File::from_raw_handle(raw) };
    let info = information(file.as_raw_handle(), "the file")?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Err("the file is not a regular file".into());
    }
    if info.nFileSizeHigh != 0 || u64::from(info.nFileSizeLow) > MAX_POLICY_BYTES {
        return Err("the file is larger than 64 KiB".into());
    }
    check_security(file.as_raw_handle(), "the file", false, &trusted)?;
    for folder in path.ancestors().skip(1) {
        check_folder(folder, &trusted)?;
    }
    let mut bytes = Vec::new();
    file.take(MAX_POLICY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("the file cannot be read ({e})"))?;
    parse_policy(&bytes).map(MachinePolicy::Requires)
}
