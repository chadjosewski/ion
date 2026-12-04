//! Windows engine credentials. No function in this module is an IPC command.
//! Creation supplies a protected, current-user-only descriptor before writing
//! bytes. Inspection and reads validate the same open handle, never a path and
//! a later reopened file. Existing credentials are never repaired or rotated.
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{null, null_mut};
use std::sync::{atomic, Mutex};

use windows_sys::Win32::Foundation::{
    GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS,
    ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_PATH_NOT_FOUND, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};
use windows_sys::Win32::Security::{
    EqualSid, GetAce, GetLengthSid, GetSecurityDescriptorControl, GetTokenInformation, IsValidAcl,
    IsValidSid, TokenUser, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, SE_DACL_PRESENT, SE_DACL_PROTECTED,
    TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, FileDispositionInfo, GetFileInformationByHandle, GetFileType,
    SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, CREATE_NEW, DELETE,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_SHARE_READ, FILE_TYPE_DISK, OPEN_EXISTING, READ_CONTROL,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::{HerdError, HerdResult};

const KEY_FILE: &str = "engine.key";
const ACCESS_ALLOWED_ACE_KIND: u8 = 0; // ACCESS_ALLOWED_ACE_TYPE in winnt.h.
static ACCESS: Mutex<()> = Mutex::new(());

fn windows_error(operation: &str, code: u32) -> HerdError {
    // Never include file content, SID, token, or arguments in an error.
    HerdError::internal(format!(
        "{operation} failed (Windows error {code}). Check Windows permissions and reopen Herd."
    ))
}

fn last_error(operation: &str) -> HerdError {
    windows_error(operation, unsafe { GetLastError() })
}

fn file_error(operation: &str, path: &str, code: u32) -> HerdError {
    // Use logical paths here so the error envelope and logs omit the user path.
    let source = std::io::Error::from_raw_os_error(code as i32);
    if crate::error::is_file_in_use(&source) {
        return HerdError::conflict(format!(
            "{path} is in use. Close the process using it and retry."
        ));
    }
    windows_error(&format!("{operation} ({path})"), code)
}

fn unusable_key(reason: &str) -> HerdError {
    HerdError::dependency(format!(
        "engine.key {reason}. Inspect it before retrying Start."
    ))
}

fn access_lock() -> HerdResult<std::sync::MutexGuard<'static, ()>> {
    ACCESS.lock().map_err(|_| {
        HerdError::internal("The credential lock is unavailable. Reopen Herd and retry.".into())
    })
}

fn wide(path: &Path) -> HerdResult<Vec<u16>> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err(HerdError::validation(
            "The credential path contains a null character. Use a valid local path and retry."
                .into(),
        ));
    }
    value.push(0);
    Ok(value)
}

struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

pub(crate) struct CurrentUser {
    // TOKEN_USER and its SID remain in this aligned allocation.
    _storage: Vec<usize>,
    sid: PSID,
}

impl CurrentUser {
    pub(crate) fn get() -> HerdResult<Self> {
        let mut raw = null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
            return Err(last_error("opening the current-user token"));
        }
        let token = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut bytes = 0;
        let sized = unsafe {
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut bytes)
        };
        if sized != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return Err(HerdError::internal(
                "Cannot determine the current-user token size. Reopen Herd in a valid Windows session.".into(),
            ));
        }
        if bytes < size_of::<TOKEN_USER>() as u32 || bytes > 64 * 1024 {
            return Err(HerdError::internal(
                "Windows returned an unexpected current-user token size. Reopen Herd and retry."
                    .into(),
            ));
        }
        let mut storage = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        if unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                storage.as_mut_ptr().cast(),
                bytes,
                &mut bytes,
            )
        } == 0
        {
            return Err(last_error("reading the current-user token"));
        }
        let sid = unsafe { (*(storage.as_ptr().cast::<TOKEN_USER>())).User.Sid };
        if sid.is_null() || unsafe { IsValidSid(sid) } == 0 {
            return Err(HerdError::internal("Windows returned an invalid current-user SID. Reopen Herd in a valid Windows session.".into()));
        }
        Ok(Self {
            _storage: storage,
            sid,
        })
    }

    pub(crate) fn sid_text(&self) -> HerdResult<String> {
        let mut raw = null_mut();
        if unsafe { ConvertSidToStringSidW(self.sid, &mut raw) } == 0 {
            return Err(last_error("encoding the current-user SID"));
        }
        let _allocation = LocalAllocation(raw.cast());
        let mut length = 0;
        while length < 256 && unsafe { *raw.add(length) } != 0 {
            length += 1;
        }
        if length == 256 {
            return Err(HerdError::internal(
                "Windows returned an unexpected current-user SID length. Reopen Herd and retry."
                    .into(),
            ));
        }
        String::from_utf16(unsafe { std::slice::from_raw_parts(raw, length) }).map_err(|_| {
            HerdError::internal(
                "Windows returned an invalid current-user SID encoding. Reopen Herd and retry."
                    .into(),
            )
        })
    }

    pub(crate) fn sid(&self) -> PSID {
        self.sid
    }
}

pub(crate) struct Descriptor(LocalAllocation);
impl Descriptor {
    pub(crate) fn from_sddl(sddl: &str) -> HerdResult<Self> {
        let value: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut raw = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                value.as_ptr(),
                1,
                &mut raw,
                null_mut(),
            )
        } == 0
        {
            return Err(last_error("building the protected security descriptor"));
        }
        Ok(Self(LocalAllocation(raw)))
    }

    pub(crate) fn owner_only(user: &CurrentUser) -> HerdResult<Self> {
        let sid = user.sid_text()?;
        // Explicit owner matters when an elevated token's default owner is a group.
        Self::from_sddl(&format!("O:{sid}D:P(A;;FA;;;{sid})"))
    }

    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0 .0,
            bInheritHandle: 0,
        }
    }
}

fn information(handle: HANDLE, path: &str) -> HerdResult<BY_HANDLE_FILE_INFORMATION> {
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK {
        return Err(HerdError::dependency(format!(
            "{path} must be on a disk filesystem. Inspect the credential location and retry."
        )));
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(file_error("Inspecting the opened object", path, unsafe {
            GetLastError()
        }));
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(HerdError::dependency(format!(
            "{path} uses a reparse point. Inspect the credential location and retry with a local directory and regular key file."
        )));
    }
    Ok(info)
}

/// Hold each directory without write/delete sharing while using the path. This
/// prevents an ancestor rename or reparse change between checks and CreateFile.
/// A missing path is reported without creating it when `create` is absent.
fn directories(dir: &Path, create: Option<&Descriptor>) -> HerdResult<Option<Vec<OwnedHandle>>> {
    if !dir.is_absolute() {
        return Err(HerdError::validation(
            "The credential directory must use an absolute local path. Check your Windows profile and retry.".into(),
        ));
    }
    let mut current = PathBuf::new();
    let mut handles = Vec::new();
    for component in dir.components() {
        match component {
            Component::Prefix(prefix) => {
                if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
                    return Err(HerdError::validation(
                        "The credential directory must use a local drive. Check your Windows profile and retry.".into(),
                    ));
                }
                current.push(prefix.as_os_str());
                continue;
            }
            Component::RootDir => current.push(component.as_os_str()),
            Component::Normal(name) => {
                let text = name.to_string_lossy();
                if text.contains(':') || text.ends_with('.') || text.ends_with(' ') {
                    return Err(HerdError::validation(
                        "The credential directory contains an ambiguous path component. Check your Windows profile and retry.".into(),
                    ));
                }
                current.push(name);
            }
            _ => {
                return Err(HerdError::validation(
                    "The credential directory contains a relative path component. Check your Windows profile and retry.".into(),
                ))
            }
        }
        let name = wide(&current)?;
        let open = || unsafe {
            CreateFileW(
                name.as_ptr(),
                // Attribute-only opens do not participate in read/delete share
                // checks. Directory read access makes the no-delete share pin
                // effective against ancestor renames until the read completes.
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        let mut raw = open();
        if raw == INVALID_HANDLE_VALUE {
            let code = unsafe { GetLastError() };
            if code != ERROR_FILE_NOT_FOUND && code != ERROR_PATH_NOT_FOUND {
                return Err(file_error(
                    "Opening a directory",
                    "credential directory",
                    code,
                ));
            }
            let Some(descriptor) = create else {
                return Ok(None);
            };
            let attributes = descriptor.attributes();
            if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 {
                let code = unsafe { GetLastError() };
                if code != ERROR_ALREADY_EXISTS {
                    return Err(file_error(
                        "Creating a directory",
                        "credential directory",
                        code,
                    ));
                }
            }
            raw = open();
            if raw == INVALID_HANDLE_VALUE {
                return Err(file_error(
                    "Opening the created directory",
                    "credential directory",
                    unsafe { GetLastError() },
                ));
            }
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        if information(handle.as_raw_handle(), "credential directory")?.dwFileAttributes
            & FILE_ATTRIBUTE_DIRECTORY
            == 0
        {
            return Err(HerdError::dependency(
                "The credential directory path refers to a file. Inspect the credential location and retry.".into(),
            ));
        }
        handles.push(handle);
    }
    Ok(Some(handles))
}

fn validate_acl(handle: HANDLE, user: &CurrentUser) -> HerdResult<()> {
    let mut owner = null_mut();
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
        return Err(windows_error(
            "Reading the security descriptor for engine.key",
            status,
        ));
    }
    let _allocation = LocalAllocation(descriptor);
    let mut control = 0;
    let mut revision = 0;
    if descriptor.is_null() {
        return Err(HerdError::internal(
            "Windows returned no security descriptor for engine.key. Check Windows permissions and retry.".into(),
        ));
    }
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(last_error(
            "Inspecting the security descriptor for engine.key",
        ));
    }
    if control & (SE_DACL_PRESENT | SE_DACL_PROTECTED) != (SE_DACL_PRESENT | SE_DACL_PROTECTED)
        || owner.is_null()
        || unsafe { IsValidSid(owner) } == 0
        || unsafe { EqualSid(owner, user.sid) } == 0
        || dacl.is_null()
        || unsafe { IsValidAcl(dacl) } == 0
        || unsafe { (*dacl).AceCount } != 1
    {
        return Err(unusable_key(
            "must have the current user as owner and a protected owner-only DACL",
        ));
    }
    let mut raw_ace = null_mut();
    if unsafe { GetAce(dacl, 0, &mut raw_ace) } == 0 || raw_ace.is_null() {
        return Err(HerdError::internal(
            "Cannot inspect the access entry for engine.key. Check Windows permissions and retry."
                .into(),
        ));
    }
    let header = unsafe { &*raw_ace.cast::<ACE_HEADER>() };
    if header.AceType != ACCESS_ALLOWED_ACE_KIND
        || header.AceFlags != 0
        || (header.AceSize as usize) < offset_of!(ACCESS_ALLOWED_ACE, SidStart) + 8
    {
        return Err(unusable_key("must grant only the current user access"));
    }
    let ace = unsafe { &*raw_ace.cast::<ACCESS_ALLOWED_ACE>() };
    let sid_offset = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
    if ace.Mask & FILE_READ_DATA == 0 {
        return Err(unusable_key("does not grant the current user read access"));
    }
    let sid: PSID = unsafe { raw_ace.cast::<u8>().add(sid_offset).cast() };
    // A SID has an eight-byte header followed by DWORD subauthorities. Bound
    // that variable payload before asking the native SID helpers to inspect it.
    let sid_bytes = 8 + unsafe { *sid.cast::<u8>().add(1) } as usize * 4;
    if sid_offset + sid_bytes > ace.Header.AceSize as usize
        || unsafe { IsValidSid(sid) } == 0
        || sid_offset + unsafe { GetLengthSid(sid) } as usize > ace.Header.AceSize as usize
        || unsafe { EqualSid(sid, user.sid) } == 0
    {
        return Err(unusable_key(
            "has an access entry that does not match the current user",
        ));
    }
    Ok(())
}

struct Secret<const N: usize>([u8; N]);
impl<const N: usize> Drop for Secret<N> {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        atomic::compiler_fence(atomic::Ordering::SeqCst);
    }
}

fn validate_object(file: &File, user: &CurrentUser) -> HerdResult<()> {
    let info = information(file.as_raw_handle(), KEY_FILE)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 || info.nNumberOfLinks != 1 {
        return Err(unusable_key("must be a regular file with one link"));
    }
    validate_acl(file.as_raw_handle(), user)
}

fn read_value(file: &mut File) -> HerdResult<Secret<64>> {
    let info = information(file.as_raw_handle(), KEY_FILE)?;
    if info.nFileSizeHigh != 0 || info.nFileSizeLow != 64 {
        return Err(unusable_key(
            "must contain exactly 64 hexadecimal characters",
        ));
    }
    let mut value = Secret([0u8; 64]);
    file.read_exact(&mut value.0)
        .map_err(|error| HerdError::io(Path::new(KEY_FILE), error))?;
    if !value.0.iter().all(u8::is_ascii_hexdigit) {
        return Err(unusable_key("contains non-hexadecimal characters"));
    }
    Ok(value)
}

fn read_file(path: &Path, user: &CurrentUser) -> HerdResult<Option<Secret<64>>> {
    let name = wide(path)?;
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
            Ok(None)
        } else if code == ERROR_ACCESS_DENIED {
            Err(HerdError::dependency(
                "The current user cannot read engine.key. Inspect its ownership and owner-only permissions before retrying.".into(),
            ))
        } else {
            Err(file_error(
                "Opening the existing credential",
                KEY_FILE,
                code,
            ))
        };
    }
    let mut file = unsafe { File::from_raw_handle(raw) };
    validate_object(&file, user)?;
    read_value(&mut file).map(Some)
}

struct CreatedFile {
    file: File,
    keep: bool,
}
impl CreatedFile {
    fn remove_by_handle(&self) -> HerdResult<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        if unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        } == 0
        {
            return Err(file_error(
                "Removing the newly created incomplete credential",
                KEY_FILE,
                unsafe { GetLastError() },
            ));
        }
        Ok(())
    }
}
impl Drop for CreatedFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = self.remove_by_handle();
        }
    }
}

fn random_key() -> HerdResult<Secret<64>> {
    let mut random = Secret([0u8; 32]);
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            random.0.as_mut_ptr(),
            32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(HerdError::internal(
            "The Windows cryptographic random generator failed to create a value for engine.key. Reopen Herd and retry.".into(),
        ));
    }
    let mut encoded = Secret([0u8; 64]);
    const HEX: &[u8] = b"0123456789abcdef";
    for (index, byte) in random.0.iter().enumerate() {
        encoded.0[index * 2] = HEX[(byte >> 4) as usize];
        encoded.0[index * 2 + 1] = HEX[(byte & 15) as usize];
    }
    Ok(encoded)
}

fn ensure_at(dir: &Path) -> HerdResult<PathBuf> {
    let _lock = access_lock()?;
    let user = CurrentUser::get()?;
    let descriptor = Descriptor::owner_only(&user)?;
    let _parents = directories(dir, Some(&descriptor))?;
    let path = dir.join(KEY_FILE);
    if read_file(&path, &user)?.is_some() {
        return Ok(path);
    }
    let name = wide(&path)?;
    let attributes = descriptor.attributes();
    let raw = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | READ_CONTROL | DELETE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        if code == ERROR_FILE_EXISTS || code == ERROR_ALREADY_EXISTS {
            return if read_file(&path, &user)?.is_some() {
                Ok(path)
            } else {
                Err(HerdError::conflict(
                    "engine.key changed during creation. Retry Start.".into(),
                ))
            };
        }
        return Err(file_error(
            "Creating the owner-only credential",
            KEY_FILE,
            code,
        ));
    }
    let mut created = CreatedFile {
        file: unsafe { File::from_raw_handle(raw) },
        keep: false,
    };
    let outcome = (|| {
        // Validate the actual handle before generating or writing any secret.
        validate_object(&created.file, &user)?;
        let value = random_key()?;
        created
            .file
            .write_all(&value.0)
            .map_err(|error| HerdError::io(Path::new(KEY_FILE), error))?;
        created
            .file
            .sync_all()
            .map_err(|error| HerdError::io(Path::new(KEY_FILE), error))?;
        Ok(())
    })();
    if let Err(error) = outcome {
        created.remove_by_handle()?;
        return Err(error);
    }
    created.keep = true;
    Ok(path)
}

fn read_at(dir: &Path) -> HerdResult<Option<Secret<64>>> {
    let _lock = access_lock()?;
    let Some(_parents) = directories(dir, None)? else {
        return Ok(None);
    };
    #[cfg(test)]
    AFTER_DIRECTORY_PINS.with(|hook| {
        if let Some(hook) = hook.borrow_mut().take() {
            hook();
        }
    });
    read_file(&dir.join(KEY_FILE), &CurrentUser::get()?)
}

#[cfg(test)]
thread_local! {
    // Exercise the real read path at the boundary before opening the key file.
    static AFTER_DIRECTORY_PINS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

/// Called only for Start when no explicit API-key argument is present.
pub(crate) fn ensure_key(root: &crate::paths::DataRoot) -> HerdResult<PathBuf> {
    ensure_at(&root.local_data_dir()?)
}

/// Backend-only: no creation, permission changes, repair, or rotation.
pub(crate) fn read_existing_key(root: &crate::paths::DataRoot) -> HerdResult<Option<String>> {
    Ok(read_at(&root.local_data_dir()?)?.map(|value| {
        // Validated ASCII. The caller must not expose this value through IPC/logs.
        String::from_utf8_lossy(&value.0).into_owned()
    }))
}

/// Doctor receives a path only after the contents and owner-only ACL pass.
pub(crate) fn inspect_key(root: &crate::paths::DataRoot) -> HerdResult<Option<PathBuf>> {
    let dir = root.local_data_dir()?;
    Ok(read_at(&dir)?.map(|_| dir.join(KEY_FILE)))
}

/// Shared argument-boundary check used by injection and bind admission.
#[cfg(test)]
fn has_key_argument(args: &[String]) -> bool {
    crate::net::has_key_argument(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use windows_sys::Win32::Security::Authorization::SetSecurityInfo;
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorDacl, UNPROTECTED_DACL_SECURITY_INFORMATION,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_WRITE, WRITE_DAC};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    const SYNTHETIC: &[u8; 64] =
        b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn native_error_credential_redacts_path_and_content() {
        let dir = Temp::new();
        let descriptor = Descriptor::owner_only(&CurrentUser::get().unwrap()).unwrap();
        fixture(&dir.0, b"synthetic-private-key-content", &descriptor);
        let error = read_at(&dir.0)
            .err()
            .expect("a malformed credential is unusable");
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "dependency.missing");
        let serialized = value.to_string();
        assert!(serialized.contains("engine.key"));
        assert!(!serialized.contains("herd-engine-key-test-"));
        assert!(!serialized.contains("synthetic-private-key-content"));
    }

    #[test]
    fn native_error_key_read_open_distinguishes_denial_from_sharing() {
        use std::os::windows::fs::OpenOptionsExt;

        let user = CurrentUser::get().unwrap();
        let sid = user.sid_text().unwrap();
        let unreadable = Temp::new();
        let descriptor =
            Descriptor::from_sddl(&format!("O:{sid}D:P(D;;0x1;;;{sid})(A;;FA;;;{sid})")).unwrap();
        fixture(&unreadable.0, SYNTHETIC, &descriptor);
        let error = read_at(&unreadable.0)
            .err()
            .expect("read access was denied");
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "dependency.missing");
        let serialized = value.to_string();
        assert!(serialized.contains(KEY_FILE));
        assert!(!serialized.contains("herd-engine-key-test-"));
        assert!(!serialized.contains(&sid));
        // DIAGNOSTIC (hosted Windows only fails here; remove once explained):
        // whether the denial above came from the raw open itself.
        let deny_probe = sharing_probe(
            &unreadable.0.join(KEY_FILE),
            FILE_GENERIC_READ | READ_CONTROL,
            FILE_SHARE_READ,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
        );

        let shared = Temp::new();
        fixture(
            &shared.0,
            SYNTHETIC,
            &Descriptor::owner_only(&user).unwrap(),
        );
        let _held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(shared.0.join(KEY_FILE))
            .unwrap();
        let error = match read_at(&shared.0) {
            Err(error) => error,
            Ok(value) => {
                // Tell a filesystem that ignores the share mode from a read path that bypasses it.
                let path = shared.0.join(KEY_FILE);
                let plain = fs::File::open(&path)
                    .map(|_| ())
                    .map_err(|error| error.raw_os_error());
                // DIAGNOSTIC: replay read_file's exact open, then drop one
                // difference from a plain open at a time.
                let (reparse, backup) = (FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS);
                let both = reparse | backup;
                let read = FILE_GENERIC_READ | READ_CONTROL;
                let share = FILE_SHARE_READ;
                let all_share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
                let matrix = [
                    ("exact", read, share, both),
                    ("no backup", read, share, reparse),
                    ("no reparse", read, share, backup),
                    ("no flags", read, share, 0),
                    ("no read_control", FILE_GENERIC_READ, share, both),
                    ("share all", read, all_share, both),
                    ("read_data only", FILE_READ_DATA, share, 0),
                ]
                .map(|(name, access, share, flags)| {
                    format!("{name}: {}", sharing_probe(&path, access, share, flags))
                })
                .join("; ");
                let held = information(_held.as_raw_handle(), KEY_FILE)
                    .map(|info| {
                        format!(
                            "vol {:x} idx {:x}:{:x}",
                            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
                        )
                    })
                    .unwrap_or_else(|_| "unknown".into());
                let command = |program: &str, args: &[&str]| {
                    std::process::Command::new(program)
                        .args(args)
                        .output()
                        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
                        .unwrap_or_else(|error| format!("{program} failed: {error}"))
                };
                let privileges = command("whoami", &["/priv"])
                    .lines()
                    .filter(|line| {
                        line.contains("SeBackupPrivilege") || line.contains("SeRestorePrivilege")
                    })
                    .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                    .collect::<Vec<_>>()
                    .join(" | ");
                let build = command("cmd", &["/c", "ver"]).trim().to_string();
                let filters = command("fltmc", &["filters"])
                    .lines()
                    .filter_map(|line| line.split_whitespace().next())
                    .filter(|name| !name.is_empty() && !name.starts_with('-') && *name != "Filter")
                    .collect::<Vec<_>>()
                    .join(",");
                panic!(
                    "read access was blocked by sharing, but the read returned Ok (key present: {}; plain open: {:?}; temp: {})\n\
                     DIAG matrix: {matrix}\n\
                     DIAG held: {held}\n\
                     DIAG deny fixture raw open: {deny_probe}\n\
                     DIAG privileges: {privileges}\n\
                     DIAG build: {build}\n\
                     DIAG filters: {filters}",
                    value.is_some(),
                    plain,
                    shared.0.display()
                )
            }
        };
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "conflict");
        assert_eq!(value["error"]["retryable"], true);
        assert!(!value.to_string().contains("herd-engine-key-test-"));
    }

    /// DIAGNOSTIC: one raw open of `path`; "ok" with the file's identity, or
    /// the Windows error code.
    fn sharing_probe(path: &Path, access: u32, share: u32, flags: u32) -> String {
        let name = wide(path).unwrap();
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                access,
                share,
                null(),
                OPEN_EXISTING,
                flags,
                null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return format!("err {}", unsafe { GetLastError() });
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        match information(handle.as_raw_handle(), KEY_FILE) {
            Ok(info) => format!(
                "ok vol {:x} idx {:x}:{:x}",
                info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
            ),
            Err(_) => "ok (no identity)".into(),
        }
    }

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "herd-engine-key-test-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(dir: &Path, bytes: &[u8], descriptor: &Descriptor) {
        let name = wide(&dir.join(KEY_FILE)).unwrap();
        let attributes = descriptor.attributes();
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE | READ_CONTROL,
                0,
                &attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        assert!(
            raw != INVALID_HANDLE_VALUE,
            "synthetic fixture creation failed"
        );
        let mut file = unsafe { File::from_raw_handle(raw) };
        file.write_all(bytes).unwrap();
    }

    fn enable_fixture_inheritance(dir: &Path, descriptor: &Descriptor) {
        // Omitting P in creation SDDL does not guarantee an unprotected result.
        // Explicitly enable inheritance on this synthetic fixture only.
        let name = wide(&dir.join(KEY_FILE)).unwrap();
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                READ_CONTROL | WRITE_DAC,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        assert!(raw != INVALID_HANDLE_VALUE);
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut present = 0;
        let mut defaulted = 0;
        let mut dacl = null_mut();
        assert!(
            unsafe {
                GetSecurityDescriptorDacl(descriptor.0 .0, &mut present, &mut dacl, &mut defaulted)
            } != 0
        );
        assert!(present != 0 && !dacl.is_null());
        assert!(
            unsafe {
                SetSecurityInfo(
                    handle.as_raw_handle(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    dacl,
                    null_mut(),
                )
            } == 0
        );
    }

    #[test]
    fn key_argument_detection_preserves_explicit_overrides() {
        for args in [
            vec!["--api-key", "synthetic"],
            vec!["--api-key-file", "C:\\synthetic.key"],
            vec!["--api-key=synthetic"],
            vec!["--api-key-file=C:\\synthetic.key"],
        ] {
            assert!(has_key_argument(
                &args.into_iter().map(str::to_owned).collect::<Vec<_>>()
            ));
        }
        for args in [
            vec![],
            vec!["--api-key-extra=x"],
            vec!["--api-key-filename=x"],
            vec!["--alias", "api-key"],
        ] {
            assert!(!has_key_argument(
                &args.into_iter().map(str::to_owned).collect::<Vec<_>>()
            ));
        }
    }

    #[test]
    fn authentication_words_used_as_other_option_values_do_not_override() {
        let detects = |args: &[&str]| {
            has_key_argument(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        for option in [
            "--alias",
            "-a",
            "--model",
            "-m",
            "--chat-template",
            "--chat-template-file",
        ] {
            for value in [
                "--api-key",
                "--api-key-file",
                "--api-key=synthetic",
                "--api-key-file=C:\\synthetic.key",
            ] {
                assert!(
                    !detects(&[option, value]),
                    "an option operand must not disable authentication"
                );
                assert!(
                    !detects(&[&format!("{option}={value}")]),
                    "an inline operand must not disable authentication"
                );
                assert!(detects(&[option, value, "--api-key", "synthetic-key"]));
            }
        }
    }

    #[test]
    fn incomplete_empty_and_ambiguous_authentication_keeps_canonical_key() {
        let detects = |args: &[&str]| {
            has_key_argument(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        for option in ["--api-key", "--api-key-file"] {
            assert!(!detects(&[option]));
            for value in ["", " ", "--alias", "--api-key-file", "--api-key=synthetic"] {
                assert!(!detects(&[option, value]));
                assert!(!detects(&[&format!("{option}={value}")]));
            }
        }
        for empty_csv in [",", ",,", "\"\"", "\"\",\"\"", " , \"\" "] {
            assert!(!detects(&["--api-key", empty_csv]));
        }
        for args in [
            vec!["--unknown", "--api-key", "synthetic"],
            vec!["--unknown", "one", "--api-key", "synthetic"],
            vec!["--unknown=value", "--api-key=synthetic"],
            vec!["--api-key=synthetic", "--unknown"],
            vec!["--api-key=synthetic", "--api-key="],
            vec!["--", "--api-key", "synthetic"],
            vec!["bare-value", "--api-key", "synthetic"],
            vec!["--mlock=true", "--api-key", "synthetic"],
        ] {
            assert!(
                !detects(&args),
                "ambiguous argv must keep canonical authentication"
            );
        }
    }

    #[test]
    fn explicit_keys_are_recognized_after_supported_generated_arguments() {
        let mut args: Vec<String> = [
            "--model",
            "C:\\models\\synthetic.gguf",
            "--host",
            "127.0.0.1",
            "--port",
            "8080",
            "--ctx-size",
            "4096",
            "--n-gpu-layers",
            "999",
            "--threads",
            "8",
            "--log-prefix",
            "--load-mode",
            "none",
            "--flash-attn",
            "on",
            "--parallel",
            "2",
            "--alias",
            "synthetic",
            "--chat-template-kwargs",
            "{}",
            "--jinja",
            "--api-key-file",
            "C:\\keys\\synthetic.key",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert!(has_key_argument(&args));
        args.extend(["--api-key=second-synthetic".into()]);
        assert!(has_key_argument(&args));
        // Old versions' bare flash-attention switch is ambiguous without the
        // binary's grammar; conservative injection remains enabled.
        assert!(!has_key_argument(&[
            "--flash-attn".into(),
            "--api-key=synthetic".into()
        ]));
    }

    #[test]
    fn read_does_not_create_directory_or_key() {
        let temp = Temp::new();
        let absent = temp.0.join("absent");
        assert!(read_at(&absent).unwrap().is_none());
        assert!(!absent.exists());
        assert!(read_at(&temp.0).unwrap().is_none());
        assert!(!temp.0.join(KEY_FILE).exists());
    }

    #[test]
    fn existing_key_read_blocks_ancestor_and_directory_rename_until_return() {
        let temp = Temp::new();
        let ancestor = temp.0.join("ancestor");
        let dir = ancestor.join("credentials");
        fs::create_dir_all(&dir).unwrap();
        fixture(
            &dir,
            SYNTHETIC,
            &Descriptor::owner_only(&CurrentUser::get().unwrap()).unwrap(),
        );
        let renamed_ancestor = temp.0.join("renamed-ancestor");
        let renamed_dir = ancestor.join("renamed-credentials");
        let (send, receive) = std::sync::mpsc::channel();
        let (hook_ancestor, hook_dir) = (ancestor.clone(), dir.clone());
        let (hook_renamed_ancestor, hook_renamed_dir) =
            (renamed_ancestor.clone(), renamed_dir.clone());
        AFTER_DIRECTORY_PINS.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                // Both mutations occur before any key-file handle could itself
                // block a rename. These are actual native filesystem operations.
                let first = fs::rename(&hook_ancestor, &hook_renamed_ancestor);
                let second = fs::rename(&hook_dir, &hook_renamed_dir);
                let _ = send.send((first, second));
            }));
        });
        let value = read_at(&dir);
        let (ancestor_result, directory_result) = receive
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("read must exercise the directory-pin boundary");
        for result in [directory_result, ancestor_result] {
            assert_eq!(
                result.err().and_then(|error| error.raw_os_error()),
                Some(windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION as i32),
                "directory pins must block rename with a sharing violation"
            );
        }
        assert!(value.unwrap().unwrap().0 == *SYNTHETIC);
        // Positive controls prove permissions allow the same mutations once
        // read_at has released its retained directory handles.
        fs::rename(&dir, &renamed_dir).unwrap();
        fs::rename(&renamed_dir, &dir).unwrap();
        fs::rename(&ancestor, &renamed_ancestor).unwrap();
        fs::rename(&renamed_ancestor, &ancestor).unwrap();
    }

    #[test]
    fn creation_is_private_random_and_repeated_ensure_preserves_key() {
        let first_dir = Temp::new();
        let second_dir = Temp::new();
        let path = ensure_at(&first_dir.0).unwrap();
        assert!(path == first_dir.0.join(KEY_FILE));
        let first = read_at(&first_dir.0).unwrap().unwrap();
        assert!(first.0.iter().all(u8::is_ascii_hexdigit));
        ensure_at(&first_dir.0).unwrap();
        let same = read_at(&first_dir.0).unwrap().unwrap();
        assert!(first.0 == same.0, "an existing key must not rotate");
        ensure_at(&second_dir.0).unwrap();
        let other = read_at(&second_dir.0).unwrap().unwrap();
        assert!(first.0 != other.0, "independent RNG samples must differ");
    }

    #[test]
    fn existing_valid_key_is_preserved_byte_for_byte() {
        let temp = Temp::new();
        fixture(
            &temp.0,
            SYNTHETIC,
            &Descriptor::owner_only(&CurrentUser::get().unwrap()).unwrap(),
        );
        ensure_at(&temp.0).unwrap();
        assert!(fs::read(temp.0.join(KEY_FILE)).unwrap() == SYNTHETIC);
    }

    #[test]
    fn malformed_private_keys_fail_without_replacement_or_disclosure() {
        for bad in [
            b"".as_slice(),
            b"synthetic-invalid",
            &[b'z'; 64],
            &[b'0'; 65],
        ] {
            let temp = Temp::new();
            fixture(
                &temp.0,
                bad,
                &Descriptor::owner_only(&CurrentUser::get().unwrap()).unwrap(),
            );
            assert!(read_at(&temp.0).is_err());
            let error = ensure_at(&temp.0)
                .expect_err("malformed key must fail")
                .to_string();
            assert!(!error.contains("synthetic-invalid"));
            assert!(fs::read(temp.0.join(KEY_FILE)).unwrap() == bad);
        }
    }

    #[test]
    fn extra_principal_or_inherited_acl_is_refused_without_repair() {
        let user = CurrentUser::get().unwrap();
        let sid = user.sid_text().unwrap();
        for (case, sddl) in [
            (
                "extra principal",
                format!("O:{sid}D:P(A;;FA;;;{sid})(A;;FR;;;WD)"),
            ),
            ("unprotected DACL", format!("O:{sid}D:(A;;FA;;;{sid})")),
        ] {
            let temp = Temp::new();
            let descriptor = Descriptor::from_sddl(&sddl).unwrap();
            fixture(&temp.0, SYNTHETIC, &descriptor);
            if case == "unprotected DACL" {
                enable_fixture_inheritance(&temp.0, &descriptor);
            }
            assert!(read_at(&temp.0).is_err(), "must reject {case}");
            assert!(ensure_at(&temp.0).is_err(), "must not repair {case}");
            assert!(fs::read(temp.0.join(KEY_FILE)).unwrap() == SYNTHETIC);
        }
    }

    #[test]
    fn directory_and_hard_link_are_refused() {
        let directory = Temp::new();
        fs::create_dir(directory.0.join(KEY_FILE)).unwrap();
        assert!(ensure_at(&directory.0).is_err());
        assert!(directory.0.join(KEY_FILE).is_dir());
        let linked = Temp::new();
        ensure_at(&linked.0).unwrap();
        fs::hard_link(linked.0.join(KEY_FILE), linked.0.join("alias.key")).unwrap();
        assert!(read_at(&linked.0).is_err());
        assert!(ensure_at(&linked.0).is_err());
        assert!(linked.0.join("alias.key").exists());
    }

    #[test]
    fn relative_device_and_network_paths_are_refused() {
        for path in [
            Path::new("relative"),
            Path::new(r"\\server\share\key"),
            Path::new(r"\\.\pipe\key"),
        ] {
            assert!(read_at(path).is_err());
            assert!(ensure_at(path).is_err());
        }
    }

    #[test]
    fn failed_creation_guard_deletes_only_its_owned_file() {
        let temp = Temp::new();
        let user = CurrentUser::get().unwrap();
        let descriptor = Descriptor::owner_only(&user).unwrap();
        let name = wide(&temp.0.join(KEY_FILE)).unwrap();
        let attributes = descriptor.attributes();
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE,
                0,
                &attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        assert!(raw != INVALID_HANDLE_VALUE);
        let guard = CreatedFile {
            file: unsafe { File::from_raw_handle(raw) },
            keep: false,
        };
        fs::write(temp.0.join("unrelated.txt"), b"synthetic unrelated file").unwrap();
        drop(guard);
        assert!(!temp.0.join(KEY_FILE).exists());
        assert!(temp.0.join("unrelated.txt").exists());
    }
}
