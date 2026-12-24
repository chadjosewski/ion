//! What a downloaded file holds. A file counts as downloaded only when ion
//! wrote it or hashed it, and its content is what Hugging Face lists.

use sha1::Sha1;
use sha2::{Digest as _, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::download_plan::PlannedFile;
use super::hf_api::HfTreeEntry;
use super::transfer::check_cancel;
use super::{is_weight, part_key, with_suffix, Manifest, Stamp, METADATA_MAX_BYTES};
use crate::{IonError, IonResult};

/// Files are hashed in blocks of this size; a cancel is seen after each.
const BLOCK: usize = 1024 * 1024;

/// The hash Hugging Face lists for a file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Digest {
    Sha256(String),
    GitBlob(String),
}

impl Digest {
    /// None when the listing names no hash of the content itself: the oid of
    /// a file in large storage is that of a pointer.
    pub(super) fn of(entry: &HfTreeEntry) -> Option<Self> {
        if let Some(lfs) = &entry.lfs {
            let sha = lfs.oid.as_deref()?;
            let valid = sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit());
            return valid.then(|| Self::Sha256(sha.to_ascii_lowercase()));
        }
        if entry.xet_hash.is_some() || entry.size? > METADATA_MAX_BYTES {
            return None;
        }
        entry.oid.clone().map(Self::GitBlob)
    }

    pub(super) fn expected(&self) -> &str {
        match self {
            Self::Sha256(hash) | Self::GitBlob(hash) => hash,
        }
    }
}

/// The hashes of a file's whole content.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Content {
    size: u64,
    sha256: String,
    /// None above METADATA_MAX_BYTES: such files are not stored in git.
    blob: Option<String>,
}

impl Content {
    /// Whether this is the content of the tree oid `oid`: its git blob id, or
    /// that of the pointer git stores for a file in large storage.
    pub(super) fn is(&self, oid: &str) -> bool {
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            self.sha256, self.size
        );
        self.blob.as_deref() == Some(oid) || blob_id(pointer.as_bytes()) == oid
    }

    pub(super) fn matches(&self, digest: &Digest) -> bool {
        self.like(digest) == digest.expected()
    }

    /// The hash to compare with `digest`.
    pub(super) fn like(&self, digest: &Digest) -> &str {
        match (digest, &self.blob) {
            (Digest::GitBlob(_), Some(blob)) => blob,
            _ => &self.sha256,
        }
    }
}

/// Hashes a file as it is read or as it arrives.
pub(super) struct Hasher {
    size: u64,
    sha256: Sha256,
    /// The content while it is small: a git blob id starts with the length.
    small: Option<Vec<u8>>,
}

impl Hasher {
    pub(super) fn new() -> Self {
        Self {
            size: 0,
            sha256: Sha256::new(),
            small: Some(Vec::new()),
        }
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        self.size += bytes.len() as u64;
        self.sha256.update(bytes);
        if self.size > METADATA_MAX_BYTES {
            self.small = None;
        } else if let Some(small) = &mut self.small {
            small.extend_from_slice(bytes);
        }
    }

    /// Read at most `limit` bytes of `path`, reporting each block's length.
    pub(super) fn read(
        &mut self,
        path: &Path,
        limit: u64,
        cancel: &AtomicBool,
        mut advanced: impl FnMut(u64),
    ) -> IonResult<()> {
        let file = fs::File::open(path).map_err(|e| IonError::io(path, e))?;
        let mut file = file.take(limit);
        let mut block = vec![0; BLOCK];
        loop {
            check_cancel(cancel)?;
            match file.read(&mut block) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    self.update(&block[..n]);
                    advanced(n as u64);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(IonError::io(path, e)),
            }
        }
    }

    pub(super) fn size(&self) -> u64 {
        self.size
    }

    pub(super) fn finish(self) -> Content {
        Content {
            size: self.size,
            sha256: hex(&self.sha256.finalize()),
            blob: self.small.map(|small| blob_id(&small)),
        }
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The git blob id of `content`: the SHA-1 of `blob <len>\0` and the content.
pub(super) fn blob_id(content: &[u8]) -> String {
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", content.len()).as_bytes());
    hash.update(content);
    hex(&hash.finalize())
}

/// The git blob id of the file at `path`, which is the oid Hugging Face lists
/// for a file not stored in LFS. None, so the file stays unproven, for a link,
/// anything but a regular file, or more than METADATA_MAX_BYTES.
pub(super) fn git_blob_id(path: &Path) -> Option<String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // Open the path itself, never what a link points to; on Unix also never
    // wait on a FIFO put there since the folder was read.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut content = Vec::new();
    file.take(METADATA_MAX_BYTES + 1)
        .read_to_end(&mut content)
        .ok()?;
    (content.len() as u64 <= METADATA_MAX_BYTES).then(|| blob_id(&content))
}

/// What a download still has to do for one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileStep {
    /// In place, and ion wrote or hashed exactly this content.
    Done,
    /// The user's edit of a small file the repo has not changed: it stays.
    Edited,
    /// The file in place has the right size, and only its hash can tell.
    Check,
    /// `<name>.part` holds all of it, already checked.
    Staged,
    /// `<name>.part` has the full size, but its content is not known.
    CheckPart,
    /// Continue `<name>.part`, which holds this many bytes.
    Resume(u64),
    /// Fetch it from the start.
    Fetch,
}

/// The step for `file` as the folder is now. Never reads a file's content.
pub(super) fn file_step(file: &PlannedFile, manifest: &Manifest) -> FileStep {
    let (Some(size), Some(now)) = (file.size, Stamp::at(&file.local)) else {
        return part_step(file, manifest);
    };
    let known = manifest
        .checked
        .get(file.repo_path)
        .is_some_and(|stamp| stamp.holds(&now));
    if known && now.size == size && is_recorded(file, manifest, file.repo_path) {
        FileStep::Done
    } else if !known && now.size == size && file.digest.is_some() {
        FileStep::Check
    } else if !known && now.size != size && is_users_edit(file, manifest) {
        FileStep::Edited
    } else {
        part_step(file, manifest)
    }
}

/// The step for `file` when the file in place does not count.
pub(super) fn part_step(file: &PlannedFile, manifest: &Manifest) -> FileStep {
    let key = part_key(file.repo_path);
    let part = Stamp::at(&with_suffix(&file.local, ".part"));
    let (Some(size), Some(part), true) = (file.size, part, is_recorded(file, manifest, &key))
    else {
        return FileStep::Fetch;
    };
    let known = manifest
        .checked
        .get(&key)
        .is_some_and(|stamp| stamp.holds(&part));
    match part.size {
        have if have == size && known => FileStep::Staged,
        have if have == size && file.digest.is_some() => FileStep::CheckPart,
        have if (1..size).contains(&have) && (known || file.digest.is_some()) => {
            FileStep::Resume(have)
        }
        _ => FileStep::Fetch,
    }
}

/// The manifest names the oid the repo lists for `file` now under `key`.
fn is_recorded(file: &PlannedFile, manifest: &Manifest, key: &str) -> bool {
    file.oid.is_some() && manifest.files.get(key).map(String::as_str) == file.oid
}

/// A small file that differs from what ion wrote, where the repo still has
/// what ion wrote: whoever changed it wants it so.
pub(super) fn is_users_edit(file: &PlannedFile, manifest: &Manifest) -> bool {
    !is_weight(file.repo_path)
        && manifest.checked.contains_key(file.repo_path)
        && is_recorded(file, manifest, file.repo_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::commands::models::{local_path_for, Loaded, MANIFEST};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant, SystemTime};

    fn content(bytes: &[u8]) -> Content {
        let mut hasher = Hasher::new();
        hasher.update(bytes);
        hasher.finish()
    }

    fn entry(json: serde_json::Value) -> HfTreeEntry {
        serde_json::from_value(json).unwrap()
    }

    /// As the public Hugging Face API listed unsloth/Qwen3-0.6B-GGUF.
    #[test]
    fn a_tree_oid_proves_the_content_of_a_file_in_large_storage() {
        let listed = entry(serde_json::json!({
            "type": "file",
            "oid": "3f6ec03c8195bda89bd65333c300a981e792bbc9",
            "size": 296238784,
            "lfs": {
                "oid": "26d035ea15c4a2853e8d20ffc56a76f6164e17dbb6c9e532c5766700c404519d",
                "size": 296238784,
                "pointerSize": 134
            },
            "xetHash": "a",
            "path": "Qwen3-0.6B-Q2_K.gguf"
        }));
        let Some(Digest::Sha256(sha256)) = Digest::of(&listed) else {
            panic!("no hash listed");
        };
        let mut content = Content {
            size: 296238784,
            sha256,
            blob: None,
        };
        let oid = listed.oid.unwrap();
        assert!(content.is(&oid));
        content.sha256.replace_range(..1, "3");
        assert!(!content.is(&oid));
    }

    #[test]
    fn a_listing_names_a_hash_of_the_content_or_none() {
        let oid = "c4d86c20cd8a0d609d7ee484d1c00128a7080a69";
        let sha = "26D035EA15C4A2853E8D20FFC56A76F6164E17DBB6C9E532C5766700C404519D";
        let file = |more: serde_json::Value| {
            let mut listed =
                serde_json::json!({"type": "file", "path": "f", "size": 3135, "oid": oid});
            let fields = listed.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            Digest::of(&entry(listed))
        };
        assert_eq!(
            file(serde_json::json!({})),
            Some(Digest::GitBlob(oid.into()))
        );
        assert_eq!(
            file(serde_json::json!({"lfs": {"oid": sha}, "xetHash": "x"})),
            Some(Digest::Sha256(sha.to_ascii_lowercase()))
        );
        for unknown in [
            serde_json::json!({"xetHash": "x"}),
            serde_json::json!({"lfs": {"oid": "26d0"}}),
            serde_json::json!({"lfs": {}}),
            serde_json::json!({"size": METADATA_MAX_BYTES + 1}),
            serde_json::json!({"size": null}),
            serde_json::json!({"oid": null}),
        ] {
            assert_eq!(file(unknown.clone()), None, "{unknown}");
        }
    }

    /// Pinned to `git hash-object` on the same bytes.
    #[test]
    fn git_blob_ids_are_what_git_computes() {
        let dir = TempDir::new("blob");
        let file = dir.path().join("f");
        for (bytes, id) in [
            (&b""[..], "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"),
            (b"hello\n", "ce013625030ba8dba906f756967f9e9ca394464a"),
            (b"MIT\n", "a22a2da24d1ceeef3d0c2f1f4f68923f55b8d4cc"),
        ] {
            fs::write(&file, bytes).unwrap();
            assert_eq!(git_blob_id(&file).as_deref(), Some(id));
            assert!(content(bytes).is(id));
            assert!(content(bytes).matches(&Digest::GitBlob(id.into())));
        }
        let hello = "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03";
        assert!(content(b"hello\n").matches(&Digest::Sha256(hello.into())));
        assert!(!content(b"hello").matches(&Digest::Sha256(hello.into())));
    }

    /// Only a regular file of at most METADATA_MAX_BYTES is hashed; anything
    /// else stays unproven.
    #[test]
    fn hashing_reads_only_small_regular_files() {
        use crate::commands::models::test_dirs::write_file;
        let dir = TempDir::new("cap");
        let file = dir.path().join("f");
        write_file(&file, METADATA_MAX_BYTES as usize);
        assert!(git_blob_id(&file).is_some());
        write_file(&file, METADATA_MAX_BYTES as usize + 1);
        assert_eq!(git_blob_id(&file), None);
        assert_eq!(git_blob_id(dir.path()), None);
        #[cfg(unix)]
        {
            fs::write(dir.path().join("small"), b"MIT\n").unwrap();
            std::os::unix::fs::symlink(dir.path().join("small"), dir.path().join("link")).unwrap();
            assert_eq!(git_blob_id(&dir.path().join("link")), None);
        }
    }

    #[test]
    fn hashing_stops_at_a_cancel() {
        let dir = TempDir::new("hash-cancel");
        let path = dir.path().join("f");
        fs::write(&path, vec![7; 5 * BLOCK]).unwrap();
        let cancel = AtomicBool::new(false);
        let mut read = 0;
        let started = Instant::now();
        let result = Hasher::new().read(&path, u64::MAX, &cancel, |n| {
            read += n;
            cancel.store(true, Ordering::Release);
        });
        assert!(matches!(result, Err(IonError::Cancelled)));
        assert_eq!(read, BLOCK as u64);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(fs::read(&path).unwrap(), vec![7; 5 * BLOCK]);
    }

    /// One planned file in a folder of its own.
    struct Case {
        dir: TempDir,
        name: &'static str,
        listed: &'static [u8],
        digest: bool,
    }

    impl Case {
        fn new(name: &'static str) -> Self {
            Self {
                dir: TempDir::new("step"),
                name,
                listed: b"new content",
                digest: true,
            }
        }

        fn without_digest(mut self) -> Self {
            self.digest = false;
            self
        }

        /// Write `bytes` and record them under `key` as the content of `oid`,
        /// changed `later` than the stamp says; no stamp without it.
        fn holds(self, key: &str, bytes: &[u8], oid: &str, later: Option<u64>) -> Self {
            let path = self.dir.path().join(key);
            fs::write(&path, bytes).unwrap();
            let mut manifest = self.manifest();
            manifest.files.insert(key.into(), oid.into());
            if let Some(seconds) = later {
                let stamp = Stamp::at(&path).unwrap();
                manifest.checked.insert(key.into(), stamp);
                let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
                file.set_modified(
                    SystemTime::UNIX_EPOCH
                        + Duration::from_nanos(stamp.modified_ns)
                        + Duration::from_secs(seconds),
                )
                .unwrap();
            }
            manifest.save(self.dir.path()).unwrap();
            self
        }

        fn manifest(&self) -> Manifest {
            match Manifest::load(self.dir.path()).unwrap() {
                Loaded::Found(manifest) => manifest,
                _ => Manifest::default(),
            }
        }

        fn step(&self) -> FileStep {
            let oid = blob_id(self.listed);
            let file = PlannedFile {
                repo_path: self.name,
                local: local_path_for(self.dir.path(), self.name).unwrap(),
                size: Some(self.listed.len() as u64),
                oid: Some(&oid),
                digest: self.digest.then(|| Digest::GitBlob(oid.clone())),
            };
            file_step(&file, &self.manifest())
        }
    }

    const NEW: &[u8] = b"new content";
    const OLD: &[u8] = b"old content";
    const NAME: &str = "m.gguf";
    const PART: &str = "m.gguf.part";

    #[test]
    fn a_file_in_place_counts_only_when_ion_knows_its_content() {
        let new = blob_id(NEW);
        let case = || Case::new(NAME);
        // Known: the repo lists the same content, or another.
        assert_eq!(
            case().holds(NAME, NEW, &new, Some(0)).step(),
            FileStep::Done
        );
        let no_digest = case().without_digest();
        assert_eq!(
            no_digest.holds(NAME, NEW, &new, Some(0)).step(),
            FileStep::Done
        );
        assert_eq!(
            case().holds(NAME, OLD, "old", Some(0)).step(),
            FileStep::Fetch
        );
        // A second either way is the rounding of some file systems.
        assert_eq!(
            case().holds(NAME, NEW, &new, Some(1)).step(),
            FileStep::Done
        );
        assert_eq!(
            case().holds(NAME, NEW, &new, Some(10)).step(),
            FileStep::Check
        );
        // No stamp: a record from 0.2.0, true or false.
        assert_eq!(case().holds(NAME, NEW, &new, None).step(), FileStep::Check);
        assert_eq!(case().holds(NAME, OLD, &new, None).step(), FileStep::Check);
        let no_digest = case().without_digest();
        assert_eq!(
            no_digest.holds(NAME, NEW, &new, None).step(),
            FileStep::Fetch
        );
        // Another size.
        assert_eq!(
            case().holds(NAME, b"old", &new, None).step(),
            FileStep::Fetch
        );
        assert_eq!(
            case().holds(NAME, b"old", "old", None).step(),
            FileStep::Fetch
        );
        // Nothing there.
        assert_eq!(case().step(), FileStep::Fetch);
    }

    #[test]
    fn without_a_usable_manifest_every_file_is_checked() {
        for manifest in [None, Some(&b"{not json"[..]), Some(b"\xff\xfe")] {
            let case = Case::new(NAME).holds(NAME, OLD, &blob_id(NEW), Some(0));
            let path = case.dir.path().join(MANIFEST);
            match manifest {
                Some(bytes) => fs::write(path, bytes).unwrap(),
                None => fs::remove_file(path).unwrap(),
            }
            assert_eq!(case.step(), FileStep::Check);
            fs::write(case.dir.path().join(NAME), b"other size").unwrap();
            assert_eq!(case.step(), FileStep::Fetch);
        }
    }

    #[test]
    fn a_partial_file_counts_only_for_the_content_it_was_started_for() {
        let new = blob_id(NEW);
        let with = |bytes: &[u8], oid: &str, later| Case::new(NAME).holds(PART, bytes, oid, later);
        let without = |bytes: &[u8], later| {
            let case = Case::new(NAME).without_digest();
            case.holds(PART, bytes, &new, later)
        };
        // Complete.
        assert_eq!(with(NEW, &new, Some(0)).step(), FileStep::Staged);
        assert_eq!(with(NEW, &new, None).step(), FileStep::CheckPart);
        assert_eq!(with(NEW, &new, Some(10)).step(), FileStep::CheckPart);
        assert_eq!(without(NEW, Some(0)).step(), FileStep::Staged);
        assert_eq!(without(NEW, None).step(), FileStep::Fetch);
        // Partial.
        assert_eq!(with(b"new", &new, None).step(), FileStep::Resume(3));
        assert_eq!(without(b"new", Some(0)).step(), FileStep::Resume(3));
        assert_eq!(without(b"new", None).step(), FileStep::Fetch);
        // Empty, too long, or another content's.
        assert_eq!(with(b"", &new, None).step(), FileStep::Fetch);
        assert_eq!(with(b"new content!", &new, Some(0)).step(), FileStep::Fetch);
        assert_eq!(with(NEW, "old", Some(0)).step(), FileStep::Fetch);
        // Beside an old file ion knows.
        let update = with(b"new", &new, None).holds(NAME, OLD, "old", Some(0));
        assert_eq!(update.step(), FileStep::Resume(3));
    }

    #[test]
    fn an_edited_small_file_stays_while_the_repo_has_not_changed_it() {
        let new = blob_id(NEW);
        let edit = |name, oid: &str| {
            let case = Case::new(name).holds(name, NEW, oid, Some(0));
            fs::write(case.dir.path().join(name), "edited").unwrap();
            case.step()
        };
        assert_eq!(edit("config.json", &new), FileStep::Edited);
        assert_eq!(edit("config.json", "old"), FileStep::Fetch);
        assert_eq!(edit(NAME, &new), FileStep::Fetch);
        // Without a stamp nothing says ion wrote it.
        let old = Case::new("config.json").holds("config.json", b"edited", &new, None);
        assert_eq!(old.step(), FileStep::Fetch);
    }
}
