//! This computer's launch policy: `required-extensions.json`, a file that
//! only administrators can write, which lists the launch policy extensions
//! every start requires. When one of them is missing from this build of
//! ion, or the file cannot be trusted, every start is refused, with launch
//! policy providers or without.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use super::decision::{missing_extension, untrusted_policy, valid_extension_id};
use super::{Decision, Extensions};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::read_policy_windows;

/// The policy file's name.
pub(crate) const POLICY_FILE: &str = "required-extensions.json";

/// The largest policy file ion reads, in bytes.
const MAX_POLICY_BYTES: u64 = 64 * 1024;

/// The most extensions one policy may require.
const MAX_REQUIRED: usize = 32;

/// How long a start waits for this computer's launch policy to be read.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// What this computer's launch policy file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MachinePolicy {
    /// There is no policy file.
    Absent,
    /// Every start requires these extensions.
    Requires(BTreeSet<String>),
}

/// `{"version":1,"required":[…]}`, with nothing else.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyFile {
    version: u64,
    required: Vec<String>,
}

/// The extension ids a policy file requires. The file holds at most 64 KiB
/// of `{"version":1,"required":[…]}` and nothing else, and lists 1 to 32 ids,
/// each following the extension id rule.
pub(crate) fn parse_policy(bytes: &[u8]) -> Result<BTreeSet<String>, String> {
    if bytes.len() as u64 > MAX_POLICY_BYTES {
        return Err("the file is larger than 64 KiB".into());
    }
    // Windows editors and PowerShell often begin a UTF-8 file with a byte
    // order mark, which is not part of the JSON.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    // serde's message can quote the file's own text, so only the position is kept.
    let file: PolicyFile = serde_json::from_slice(bytes).map_err(|e| {
        format!(
            "the file is not a launch policy ion can read (line {}, column {})",
            e.line(),
            e.column()
        )
    })?;
    if file.version != 1 {
        return Err(format!(
            "the file has version {}, and this ion reads version 1",
            file.version
        ));
    }
    if file.required.is_empty() || file.required.len() > MAX_REQUIRED {
        return Err("the file must list 1 to 32 required extensions".into());
    }
    if let Some(index) = file.required.iter().position(|id| !valid_extension_id(id)) {
        return Err(format!(
            "required entry {} is not a valid extension id",
            index + 1
        ));
    }
    Ok(file.required.into_iter().collect())
}

/// The refusal that `read`, this computer's launch policy as read from the
/// file at `path`, gives a build whose providers have the ids `present`.
/// It is None when there is no policy file or nothing it requires is
/// missing. A policy that cannot be read or trusted, `Err(why)`, refuses.
pub(crate) fn decision_for(
    read: Result<MachinePolicy, String>,
    present: &BTreeSet<String>,
    path: &str,
) -> Option<Decision> {
    match read {
        Ok(MachinePolicy::Absent) => None,
        Ok(MachinePolicy::Requires(required)) => required
            .iter()
            .find(|id| !present.contains(*id))
            .map(|id| missing_extension(id)),
        Err(why) => Some(untrusted_policy(path, &why)),
    }
}

/// `decision_for` this computer's policy file. It reads the file, so it
/// blocks.
pub(crate) fn machine_decision(present: &BTreeSet<String>) -> Option<Decision> {
    match policy_path() {
        Ok(path) => decision_for(read_policy(&path), present, &path.display().to_string()),
        Err(why) => decision_for(Err(why), present, POLICY_FILE),
    }
}

/// Where this computer's launch policy file lives. Only administrators can
/// write there.
#[cfg(target_os = "macos")]
pub(crate) fn policy_path() -> Result<PathBuf, String> {
    Ok(Path::new("/Library/Application Support/Ion").join(POLICY_FILE))
}

/// Where this computer's launch policy file lives. Only administrators can
/// write there.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn policy_path() -> Result<PathBuf, String> {
    Ok(Path::new("/etc/ion-llm").join(POLICY_FILE))
}

/// Where this computer's launch policy file lives: `ion` in the Program
/// Files folder that Windows reports (NTFS ignores case, so v0.1.0's `Ion`
/// is the same folder), where standard users cannot create a
/// folder or a file. ion itself never reads the ProgramFiles or SystemDrive
/// variables, which any user can change. Whether the known-folder call
/// follows a changed process environment is not verified yet: the
/// maintainer checks it on Windows before release.
#[cfg(windows)]
pub(crate) fn policy_path() -> Result<PathBuf, String> {
    windows::program_files().map(|folder| folder.join("ion").join(POLICY_FILE))
}

/// Reads the policy file at `path`: the file and every folder above it must
/// be root's.
#[cfg(unix)]
fn read_policy(path: &Path) -> Result<MachinePolicy, String> {
    read_policy_unix(path, 0, Path::new("/"))
}

#[cfg(windows)]
fn read_policy(path: &Path) -> Result<MachinePolicy, String> {
    read_policy_windows(path)
}

/// Reads the policy file at `path` on Unix. A missing file is `Absent`. The
/// file must be a regular file, not a symbolic link, owned by `owner`,
/// writable by no other account and at most 64 KiB. Every folder from its
/// parent up to and including `stop_at` must be a folder, not a symbolic
/// link, owned by `owner` and writable by no other account.
#[cfg(unix)]
pub(crate) fn read_policy_unix(
    path: &Path,
    owner: u32,
    stop_at: &Path,
) -> Result<MachinePolicy, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    // O_NOFOLLOW refuses a symbolic link in the file's place. O_NONBLOCK
    // keeps a FIFO there from blocking the open; the checks below refuse it.
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return Ok(MachinePolicy::Absent),
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err("the policy path contains a symbolic link or symbolic-link loop".into())
        }
        Err(e) => return Err(format!("the file cannot be opened ({e})")),
    };
    // fstat: the checks apply to the file ion opened, whatever the path
    // names by now.
    let meta = file
        .metadata()
        .map_err(|e| format!("the file cannot be inspected ({e})"))?;
    if !meta.file_type().is_file() {
        return Err("the file is not a regular file".into());
    }
    unix_protected("the file", &meta, owner)?;
    if meta.len() > MAX_POLICY_BYTES {
        return Err("the file is larger than 64 KiB".into());
    }
    let mut folder = path.parent();
    loop {
        let Some(dir) = folder else {
            return Err(format!("the file is not inside {}", stop_at.display()));
        };
        let subject = format!("the folder {}", dir.display());
        let meta = std::fs::symlink_metadata(dir)
            .map_err(|e| format!("{subject} cannot be inspected ({e})"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("{subject} is a symbolic link"));
        }
        if !meta.is_dir() {
            return Err(format!("{subject} is not a folder"));
        }
        unix_protected(&subject, &meta, owner)?;
        if dir == stop_at {
            break;
        }
        folder = dir.parent();
    }
    let mut bytes = Vec::new();
    file.take(MAX_POLICY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("the file cannot be read ({e})"))?;
    parse_policy(&bytes).map(MachinePolicy::Requires)
}

/// Whether `subject`, described by `meta`, belongs to `owner` and no other
/// account can write it.
#[cfg(unix)]
fn unix_protected(subject: &str, meta: &std::fs::Metadata, owner: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    if meta.uid() != owner {
        return Err(format!("{subject} has an owner ion does not trust"));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!("{subject} is writable by other accounts"));
    }
    Ok(())
}

/// Runs `ext`'s machine policy check on a blocking thread and waits up to
/// `timeout` for it (`READ_TIMEOUT` outside tests). `Ok(None)` allows the
/// start and `Ok(Some(refusal))` refuses it; a check that panics refuses
/// too. `Err` means the check did not finish in time.
pub(crate) async fn decide_in_time(
    ext: &Extensions,
    timeout: Duration,
) -> Result<Option<Decision>, tokio::time::error::Elapsed> {
    let check = ext.machine_policy.unwrap_or(machine_decision);
    let present = ext.extension_ids();
    let checked = tokio::time::timeout(
        timeout,
        tokio::task::spawn_blocking(move || check(&present)),
    )
    .await?;
    Ok(checked.unwrap_or_else(|_| Some(unread_policy())))
}

/// The refusal from `ext`'s machine policy, if any. A check that does not
/// finish within `READ_TIMEOUT` refuses.
pub(crate) async fn refusal(ext: &Extensions) -> Option<Decision> {
    refusal_within(ext, READ_TIMEOUT).await
}

/// `refusal`, waiting up to `timeout` for the check.
async fn refusal_within(ext: &Extensions, timeout: Duration) -> Option<Decision> {
    decide_in_time(ext, timeout)
        .await
        .unwrap_or_else(|_| Some(unread_policy()))
}

/// ion's refusal when it could not finish reading the policy.
fn unread_policy() -> Decision {
    untrusted_policy(POLICY_FILE, "ion could not finish reading the file")
}

/// Windows' access rules, as `windows::read_policy_windows` checks them.
/// The rules are plain functions, so they are tested on every OS.
#[cfg(any(windows, test))]
pub(crate) mod acl_rules {
    /// LocalSystem, the Administrators group and the TrustedInstaller
    /// service.
    pub(crate) const TRUSTED_SIDS: [&str; 3] = [
        "S-1-5-18",
        "S-1-5-32-544",
        "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
    ];

    /// ACCESS_ALLOWED_ACE_TYPE.
    pub(crate) const ALLOWED: u8 = 0;
    /// ACCESS_DENIED_ACE_TYPE.
    const DENIED: u8 = 1;
    /// INHERIT_ONLY_ACE: the rule applies only to objects created inside.
    const INHERIT_ONLY: u8 = 0x08;

    /// Rights that change a file: write and append data, write extended
    /// attributes and attributes, delete, write the DACL, take ownership,
    /// and the generic all and write rights.
    const FILE_TAMPERING: u32 =
        0x2 | 0x4 | 0x10 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;
    /// Rights that let an account replace what a folder holds: delete or
    /// rename the folder, delete a child, write the DACL, take ownership,
    /// and the generic all right.
    const DIRECTORY_TAMPERING: u32 = 0x1_0000 | 0x40 | 0x4_0000 | 0x8_0000 | 0x1000_0000;

    pub(crate) const WRITABLE: &str = "writable by other accounts";
    pub(crate) const UNCHECKABLE: &str = "has an access rule ion cannot check";
    pub(crate) const UNTRUSTED_OWNER: &str = "has an owner ion does not trust";

    /// One access rule (ACE) as the reader saw it.
    #[derive(Debug, Clone, Copy)]
    pub(crate) enum AceView {
        /// A rule ion read: its type and flags, whether its account is in
        /// `TRUSTED_SIDS`, and its access mask.
        Rule {
            ace_type: u8,
            flags: u8,
            trusted: bool,
            mask: u32,
        },
        /// A rule, or a list of rules, that ion could not read.
        Unreadable,
    }

    /// Whether `mask` grants a right that lets an account change the
    /// policy: the file's contents, or a folder's entries.
    pub(crate) fn grants_tampering(mask: u32, is_directory: bool) -> bool {
        let tampering = if is_directory {
            DIRECTORY_TAMPERING
        } else {
            FILE_TAMPERING
        };
        mask & tampering != 0
    }

    /// The problem with one access rule (ACE), if any. A rule that applies
    /// only to objects created inside, and a deny rule, which grants
    /// nothing, are skipped. Any other kind of rule but an allow rule is one
    /// ion cannot check. An allow rule for an account outside
    /// `TRUSTED_SIDS` must not grant a tampering right.
    pub(crate) fn ace_problem(
        ace_type: u8,
        flags: u8,
        trusted: bool,
        mask: u32,
        is_directory: bool,
    ) -> Option<&'static str> {
        if flags & INHERIT_ONLY != 0 || ace_type == DENIED {
            return None;
        }
        if ace_type != ALLOWED {
            return Some(UNCHECKABLE);
        }
        (!trusted && grants_tampering(mask, is_directory)).then_some(WRITABLE)
    }

    /// The first problem with one object on the policy's path: the file, or
    /// any folder above it. Its owner must be in `TRUSTED_SIDS`, because an
    /// owner can always rewrite the object's access rules. An object without
    /// a DACL (`aces` None) grants every account every right. Then each rule
    /// must pass `ace_problem`, in order.
    pub(crate) fn object_problem(
        owner_trusted: bool,
        aces: Option<&[AceView]>,
        is_directory: bool,
    ) -> Option<&'static str> {
        if !owner_trusted {
            return Some(UNTRUSTED_OWNER);
        }
        let Some(aces) = aces else {
            return Some(WRITABLE);
        };
        aces.iter().find_map(|ace| match *ace {
            AceView::Rule {
                ace_type,
                flags,
                trusted,
                mask,
            } => ace_problem(ace_type, flags, trusted, mask, is_directory),
            AceView::Unreadable => Some(UNCHECKABLE),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::launch_policy::{Extensions, Purpose, ServerConfig};
    use std::fs;
    #[test]
    fn policy_files_list_extension_ids_and_nothing_else() {
        assert_eq!(
            parse_policy(br#"{"version":1,"required":["example.policy"]}"#)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            ["example.policy"]
        );
        for bad in [
            &br#"{"version":2,"required":["a"]}"#[..],
            br#"{"version":1,"required":[]}"#,
            br#"{"version":1,"required":["Bad Id"]}"#,
            br#"{"version":1,"required":["a"],"extra":true}"#,
            b"",
            b"not json",
        ] {
            assert!(parse_policy(bad).is_err());
        }
    }
    #[test]
    fn a_missing_required_extension_refuses_every_start() {
        let need = |ids: &[&str]| {
            Ok(MachinePolicy::Requires(
                ids.iter().map(|s| s.to_string()).collect(),
            ))
        };
        let present: BTreeSet<String> = ["example.policy".to_string()].into();
        assert!(
            decision_for(Ok(MachinePolicy::Absent), &present, "p").is_none()
                && decision_for(need(&["example.policy"]), &present, "p").is_none()
        );
        let refused = decision_for(need(&["example.other"]), &present, "p").unwrap();
        assert!(
            refused.is_refusal()
                && refused.headline.contains("example.other")
                && !refused.blocks_save
                && !refused.transient
        );
        let untrusted = decision_for(
            Err("the file is writable by other accounts".into()),
            &present,
            "/etc/ion-llm/required-extensions.json",
        )
        .unwrap();
        assert!(
            untrusted.headline.contains("cannot be used")
                && untrusted.findings[0].value.as_deref()
                    == Some("/etc/ion-llm/required-extensions.json")
        );
    }
    #[cfg(unix)]
    #[test]
    fn unix_policy_files_must_be_protected_regular_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("machine-policy");
        let (root, owner) = (dir.path(), unsafe { libc::geteuid() });
        // Two folders between the file and stop_at, so the walk must go past the first.
        let (above, folder) = (root.join("a"), root.join("a").join("ion-llm"));
        let file = folder.join(POLICY_FILE);
        let mode = |p: &Path, m| fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
        mode(root, 0o755);
        assert!(matches!(
            read_policy_unix(&file, owner, root),
            Ok(MachinePolicy::Absent)
        ));
        fs::create_dir_all(&folder).unwrap();
        fs::write(&file, br#"{"version":1,"required":["example.policy"]}"#).unwrap();
        mode(&above, 0o755);
        mode(&folder, 0o755);
        mode(&file, 0o644);
        assert!(matches!(
            read_policy_unix(&file, owner, root),
            Ok(MachinePolicy::Requires(_))
        ));
        assert!(
            read_policy_unix(&file, owner + 1, root).is_err(),
            "wrong owner"
        );
        mode(&file, 0o664);
        assert!(
            read_policy_unix(&file, owner, root).is_err(),
            "group-writable file"
        );
        mode(&file, 0o646);
        assert!(
            read_policy_unix(&file, owner, root).is_err(),
            "file writable by others"
        );
        mode(&file, 0o644);
        mode(&folder, 0o777);
        assert!(
            read_policy_unix(&file, owner, root).is_err(),
            "writable folder"
        );
        mode(&folder, 0o757);
        assert!(
            read_policy_unix(&file, owner, root).is_err(),
            "folder writable by others"
        );
        mode(&folder, 0o755);
        mode(&above, 0o777);
        assert!(
            read_policy_unix(&file, owner, root).is_err(),
            "writable folder above the parent"
        );
        mode(&above, 0o755);
        assert!(matches!(
            read_policy_unix(&file, owner, root),
            Ok(MachinePolicy::Requires(_))
        ));
        std::os::unix::fs::symlink(&file, folder.join("link.json")).unwrap();
        assert!(
            read_policy_unix(&folder.join("link.json"), owner, root).is_err(),
            "symlink"
        );
    }
    #[cfg(unix)]
    #[test]
    fn unix_policy_rejects_linked_folders_and_fifos_without_waiting_for_a_writer() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
        let dir = TempDir::new("policy-links-and-fifo");
        let root = dir.path();
        let owner = unsafe { libc::geteuid() };
        fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
        let real = root.join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            real.join(POLICY_FILE),
            br#"{"version":1,"required":["example.policy"]}"#,
        )
        .unwrap();
        symlink(&real, root.join("linked")).unwrap();
        let error =
            read_policy_unix(&root.join("linked").join(POLICY_FILE), owner, root).unwrap_err();
        assert!(
            error.contains("the folder") && error.contains("is a symbolic link"),
            "{error}"
        );
        symlink("loop", root.join("loop")).unwrap();
        let error =
            read_policy_unix(&root.join("loop").join(POLICY_FILE), owner, root).unwrap_err();
        assert!(
            error.contains("policy path") && error.contains("symbolic-link loop"),
            "{error}"
        );

        let fifo = root.join("fifo");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is NUL-terminated and belongs to this test's directory.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (sent, received) = std::sync::mpsc::channel();
        let (path, stop_at) = (fifo.clone(), root.to_path_buf());
        let worker = std::thread::spawn(move || {
            sent.send(read_policy_unix(&path, owner, &stop_at)).unwrap();
        });
        let result = received.recv_timeout(Duration::from_secs(2));
        // If O_NONBLOCK regresses, release the blocked open before failing so
        // the test does not leave a thread or FIFO waiter behind.
        let unblock = result.as_ref().err().map(|_| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&fifo)
                .unwrap()
        });
        worker.join().unwrap();
        drop(unblock);
        assert_eq!(
            result.expect("policy open blocked on a FIFO").unwrap_err(),
            "the file is not a regular file"
        );
    }
    #[test]
    fn windows_rules_refuse_rights_that_replace_the_policy() {
        use acl_rules::*;
        assert!(
            !grants_tampering(0x0012_00A9, false)
                && grants_tampering(0x0000_0002, false)
                && !grants_tampering(0x0000_0006, true)
        );
        for mask in [
            0x0001_0000,
            0x0000_0040,
            0x0004_0000,
            0x0008_0000,
            0x1000_0000,
        ] {
            assert!(grants_tampering(mask, true), "{mask:#x}");
        }
        // Every right that changes a file: write and append data, extended attributes, attributes,
        // delete, the DACL, the owner, and the generic all and write rights.
        for mask in [
            0x2,
            0x4,
            0x10,
            0x100,
            0x1_0000,
            0x4_0000,
            0x8_0000,
            0x1000_0000,
            0x4000_0000,
        ] {
            assert!(grants_tampering(mask, false), "{mask:#x}");
        }
        assert_eq!(
            ace_problem(0, 0, false, 0x4_0000, false),
            Some(WRITABLE),
            "write the DACL"
        );
        assert_eq!(TRUSTED_SIDS[1], "S-1-5-32-544");
        assert_eq!(
            ace_problem(0, 0x08, false, 0x2, false),
            None,
            "inherit-only"
        );
        assert_eq!(
            ace_problem(0, 0, true, 0x001F_01FF, false),
            None,
            "trusted account"
        );
        assert_eq!(
            ace_problem(0, 0, false, 0x0012_00A9, false),
            None,
            "read and execute"
        );
        assert_eq!(
            ace_problem(0, 0, false, 0x2, false),
            Some("writable by other accounts")
        );
        assert_eq!(
            ace_problem(1, 0, false, 0x2, false),
            None,
            "a deny rule grants nothing"
        );
        assert!(
            ace_problem(9, 0, false, 0x2, false).is_some(),
            "an ACE kind ion does not check"
        );
    }
    #[tokio::test]
    async fn the_machine_policy_applies_without_providers() {
        let (_root_dir, root) =
            crate::paths::root_tests::temp_root("the_machine_policy_applies_without_providers");
        fn refusing(_: &BTreeSet<String>) -> Option<Decision> {
            Some(crate::launch_policy::decision::missing_extension(
                "example.other",
            ))
        }
        let ext = Extensions {
            machine_policy: Some(refusing),
            ..Extensions::none()
        };
        let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/no-such/model.gguf", "host": "127.0.0.1", "port": 1})).unwrap();
        let d = crate::commands::server::check_config(&ext, &root, config, Purpose::Check, None)
            .await
            .unwrap();
        assert!(d.is_refusal() && d.headline.contains("example.other"));
    }
    #[tokio::test]
    async fn starts_refuse_under_the_machine_policy_and_saves_skip_it() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "starts_refuse_under_the_machine_policy_and_saves_skip_it",
        );
        use crate::launch_policy::pipeline::{admit_by, Request, Verdict};
        fn refusing(_: &BTreeSet<String>) -> Option<Decision> {
            Some(crate::launch_policy::decision::missing_extension(
                "example.other",
            ))
        }
        let ext = Extensions {
            machine_policy: Some(refusing),
            ..Extensions::none()
        };
        let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/no-such/model.gguf", "host": "127.0.0.1", "port": 1})).unwrap();
        let request = Request {
            config: config.clone(),
            purpose: Purpose::Start,
            replacing: None,
            confirmed: Default::default(),
        };
        // Not about the deadline: a busy machine must not reach it.
        let by = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        let verdict = admit_by(
            &ext,
            std::sync::Arc::new(crate::engine::launch::test_resolved()),
            request,
            by,
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Refused(d) if d.headline.contains("example.other")),
            "a start with no providers is refused"
        );
        let save = crate::commands::server::check_config(&ext, &root, config, Purpose::Save, None)
            .await
            .unwrap();
        assert_eq!(
            save,
            Decision::admit(),
            "a save skips the machine policy, which never blocks saving"
        );
    }
    fn panics(_: &BTreeSet<String>) -> Option<Decision> {
        panic!("conformance: machine policy panic")
    }
    fn hangs(_: &BTreeSet<String>) -> Option<Decision> {
        std::thread::sleep(std::time::Duration::from_secs(1));
        None
    }
    #[tokio::test]
    async fn a_policy_check_that_panics_or_does_not_finish_refuses() {
        use crate::launch_policy::pipeline::{admit_by, Request, Verdict};
        let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/no-such/model.gguf", "host": "127.0.0.1", "port": 1})).unwrap();
        let request = Request {
            config,
            purpose: Purpose::Start,
            replacing: None,
            confirmed: Default::default(),
        };
        // Not about the deadline: a busy machine must not reach it.
        let by = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        let ext = Extensions {
            machine_policy: Some(panics),
            ..Extensions::none()
        };
        let verdict = admit_by(
            &ext,
            std::sync::Arc::new(crate::engine::launch::test_resolved()),
            request,
            by,
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Refused(d) if d.headline.contains("cannot be used")),
            "a check that panics refuses"
        );
        let ext = Extensions {
            machine_policy: Some(hangs),
            ..Extensions::none()
        };
        let refused = refusal_within(&ext, std::time::Duration::from_millis(50))
            .await
            .expect("a check that does not finish refuses");
        assert!(
            refused.headline.contains("cannot be used")
                && refused.findings[0]
                    .text
                    .contains("could not finish reading"),
            "{refused:?}"
        );
        assert!(
            decide_in_time(&ext, std::time::Duration::from_millis(50))
                .await
                .is_err(),
            "the caller learns that the check ran out of time"
        );
    }
    struct TooNew;
    impl crate::launch_policy::Provider for TooNew {
        fn extension_id(&self) -> &str {
            "example.policy"
        }
        fn surface_version(&self) -> u32 {
            crate::launch_policy::SURFACE_VERSION + 1
        }
    }
    impl crate::launch_policy::Admission for TooNew {
        fn decide(&self, _: &crate::launch_policy::LaunchView) -> Decision {
            Decision::admit()
        }
    }
    fn requires_example_policy(present: &BTreeSet<String>) -> Option<Decision> {
        decision_for(
            Ok(MachinePolicy::Requires(
                ["example.policy".to_string()].into(),
            )),
            present,
            "p",
        )
    }
    #[tokio::test]
    async fn a_required_provider_that_failed_registration_is_reported_as_registered_incorrectly() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "a_required_provider_that_failed_registration_is_reported_as_registered_incorrectly",
        );
        use crate::launch_policy::pipeline::{admit_staged, Request, Verdict};
        use crate::logging::RefusalStage;
        let ext = Extensions {
            machine_policy: Some(requires_example_policy),
            ..Extensions::none().with_admission(std::sync::Arc::new(TooNew))
        };
        assert!(
            ext.problems.len() == 1 && requires_example_policy(&ext.extension_ids()).is_some(),
            "both problems are present"
        );
        let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/no-such/model.gguf", "host": "127.0.0.1", "port": 1})).unwrap();
        let request = Request {
            config: config.clone(),
            purpose: Purpose::Start,
            replacing: None,
            confirmed: Default::default(),
        };
        // Not about the deadline: a busy machine must not reach it.
        let by = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        let (verdict, stage) = admit_staged(
            &ext,
            std::sync::Arc::new(crate::engine::launch::test_resolved()),
            request,
            by,
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Refused(d) if d.headline.contains("registered incorrectly")),
            "Start"
        );
        assert!(matches!(stage, RefusalStage::Registration), "{stage:?}");
        let check =
            crate::commands::server::check_config(&ext, &root, config, Purpose::Check, None)
                .await
                .unwrap();
        assert!(
            check.headline.contains("registered incorrectly"),
            "Check: {check:?}"
        );
    }
    #[test]
    fn windows_rules_require_a_trusted_owner_on_the_file_and_every_folder() {
        use acl_rules::*;
        let rule = |ace_type, flags, trusted, mask| AceView::Rule {
            ace_type,
            flags,
            trusted,
            mask,
        };
        // Full control for a trusted account, an inherit-only rule, and read and add-file rights for others.
        let folder = [
            rule(0, 0x03, true, 0x001F_01FF),
            rule(0, 0x0B, false, 0x1000_0000),
            rule(0, 0x03, false, 0x0012_00A9),
            rule(0, 0x02, false, 0x0000_0116),
        ];
        assert_eq!(
            object_problem(true, Some(&folder), true),
            None,
            "a folder ion trusts"
        );
        assert_eq!(
            object_problem(false, Some(&folder), true),
            Some("has an owner ion does not trust"),
            "an untrusted folder owner"
        );
        assert_eq!(
            object_problem(false, Some(&[]), false),
            Some("has an owner ion does not trust"),
            "an untrusted file owner"
        );
        assert_eq!(
            object_problem(false, Some(&[AceView::Unreadable]), true),
            Some("has an owner ion does not trust"),
            "the owner comes first"
        );
        assert_eq!(
            object_problem(true, None, true),
            Some("writable by other accounts"),
            "no DACL grants every right"
        );
        assert_eq!(
            object_problem(true, Some(&[rule(0, 0, false, 0x40)]), true),
            Some("writable by other accounts"),
            "delete a child"
        );
        assert_eq!(
            object_problem(
                true,
                Some(&[rule(1, 0, false, 0x001F_01FF), AceView::Unreadable]),
                false
            ),
            Some("has an access rule ion cannot check")
        );
    }
    #[test]
    fn a_utf8_byte_order_mark_is_not_part_of_the_policy() {
        assert!(
            parse_policy(b"\xEF\xBB\xBF{\"version\":1,\"required\":[\"example.policy\"]}").is_ok()
        );
        assert!(
            parse_policy(b"\xEF\xBB\xBF").is_err()
                && parse_policy(b"\xEF\xBB\xBF\xEF\xBB\xBF{\"version\":1,\"required\":[\"a\"]}")
                    .is_err()
        );
    }
    #[cfg(unix)]
    #[test]
    fn the_policy_file_lives_where_only_administrators_write() {
        let expected = if cfg!(target_os = "macos") {
            "/Library/Application Support/Ion/required-extensions.json"
        } else {
            "/etc/ion-llm/required-extensions.json"
        };
        assert_eq!(policy_path().unwrap(), Path::new(expected));
    }
    #[cfg(windows)]
    #[test]
    fn the_windows_policy_file_lives_in_an_ion_folder_under_program_files() {
        let path = policy_path().unwrap();
        assert_eq!(path.file_name().unwrap(), POLICY_FILE);
        // NTFS ignores case, so a v0.1.0 "Ion" folder is the same folder.
        assert_eq!(path.parent().unwrap().file_name().unwrap(), "ion");
        assert_eq!(
            path.parent().unwrap().parent().unwrap(),
            windows::program_files().unwrap()
        );
    }
    #[cfg(windows)]
    #[test]
    fn windows_policy_files_owned_by_a_user_are_untrusted() {
        use crate::engine_key::{CurrentUser, Descriptor};
        use std::io::Write;
        use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE,
        };
        let dir = TempDir::new("machine-policy-win");
        let file = dir.path().join(POLICY_FILE);
        // An explicit user owner: an elevated token's default owner is the Administrators group, which ion trusts.
        let descriptor = Descriptor::owner_only(&CurrentUser::get().unwrap()).unwrap();
        let attributes = descriptor.attributes();
        let name: Vec<u16> = file.as_os_str().encode_wide().chain(Some(0)).collect();
        let raw = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_GENERIC_WRITE,
                0,
                &attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(
            raw, INVALID_HANDLE_VALUE,
            "creating the user-owned policy file"
        );
        let mut out = unsafe { fs::File::from_raw_handle(raw) };
        out.write_all(br#"{"version":1,"required":["example.policy"]}"#)
            .unwrap();
        drop(out);
        let error = read_policy_windows(&file).unwrap_err();
        assert!(error.contains("owner"), "{error}");
    }
}
